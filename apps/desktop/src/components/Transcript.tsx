import type {
  CommandResult,
  Command,
  DocumentView,
  PartialView,
  SegmentView,
  SuggestionView,
  TextSpan,
} from "@desktop-asr/contract";
import { createPortal } from "react-dom";
import {
  memo,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type ClipboardEvent,
  type KeyboardEvent,
  type RefObject,
  type MouseEvent,
  type ReactNode,
} from "react";
import { graphemeLength, graphemeOffsetFromCodeUnit, graphemes } from "../app/textOffsets.ts";
import { markedTextRuns } from "../app/suggestionMarks.ts";
import { centerSegment } from "../app/centerSegment.ts";
import {
  buildParagraphs,
  reuseParagraphs,
  segmentSpeakerKey,
  type Paragraph,
} from "../app/paragraphs.ts";
import { SpeakerNameEditor } from "./SpeakerNameEditor.tsx";
import {
  paragraphTail,
  planParagraphBreak,
  planSplitSpeakers,
} from "../app/splitSpeakers.ts";
import { speakerColorIndex } from "../app/timelineView.ts";
import { useCrossSelection } from "../app/useCrossSelection.ts";
import { decideEditKey } from "../app/editKeyPolicy.ts";
import {
  NON_TEXT_ATTR,
  SEGMENT_TEXT_ATTR,
  domPointIn,
  pointFromDom,
  segmentsInSpan,
  selectionSpan,
  spanEditOp,
  spanText,
  extendStep,
  startsComposition,
} from "../app/documentSelection.ts";
import { minimalSegmentOps } from "../app/textDiff.ts";
import { DEFAULT_LINE_HEIGHT } from "../app/lineHeight.ts";
import { DEFAULT_PARTIAL_RATE } from "../app/typewriter.ts";
import {
  moveCaretVertically,
  type CaretGoal,
} from "../app/verticalCaret.ts";
import { useTypewriter } from "../app/useTypewriter.ts";
import { speakerBlocks, toSpeakerText } from "../app/transcriptExport.ts";
import styles from "./Transcript.module.css";

const SUGGESTION_KIND: Record<SuggestionView["kind"], string> = {
  normalized: "正文化",
  correction: "補正",
  homophone: "同音異義",
};

interface SuggestionUi {
  show: (segmentId: string, element: HTMLElement) => void;
  hide: () => void;
}

/** 本文要素から、話者名など本文でない文字を除いた文字列。 */
function editablePlainText(host: HTMLElement): string {
  const walker = host.ownerDocument.createTreeWalker(
    host,
    NodeFilter.SHOW_TEXT,
  );
  let text = "";
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (node.parentElement?.closest(`[${NON_TEXT_ATTR}]`)) continue;
    text += node.textContent ?? "";
  }
  return text.replaceAll(/\r?\n/g, "");
}

function paintTextRuns(
  host: HTMLElement,
  segment: SegmentView,
  runs: ReturnType<typeof markedTextRuns>,
  suggestions: SuggestionUi,
) {
  // 同じ内容なら描き直さない（テキストノードを作り直すと選択・キャレットが外れる）。
  const key = JSON.stringify([
    segment.id,
    segment.speakerSpans.length > 1,
    runs.map((run) => [
      run.text,
      run.speaker,
      run.suggestions.map((item) => item.id),
    ]),
  ]);
  if (host.dataset.painted === key && editablePlainText(host) === segment.text) {
    return;
  }
  host.dataset.painted = key;
  const doc = host.ownerDocument;
  host.replaceChildren();
  runs.forEach((run, index) => {
    const wrap = doc.createElement("span");
    if (
      run.speaker &&
      segment.speakerSpans.length > 1 &&
      runs[index - 1]?.speaker !== run.speaker
    ) {
      const label = doc.createElement("span");
      label.className = styles.inlineSpeaker ?? "";
      label.setAttribute(NON_TEXT_ATTR, "");
      label.contentEditable = "false";
      label.textContent = run.speaker;
      wrap.append(label);
    }
    if (run.suggestions.length > 0) {
      const mark = doc.createElement("span");
      mark.className = styles.suggestionMark ?? "";
      mark.textContent = run.text;
      mark.addEventListener("mouseenter", () =>
        suggestions.show(segment.id, mark),
      );
      mark.addEventListener("mouseleave", () => suggestions.hide());
      wrap.append(mark);
    } else {
      wrap.append(run.text);
    }
    host.append(wrap);
  });
}

function placeCaret(host: HTMLElement, at: "start" | "end") {
  const codeUnit = at === "start" ? 0 : editablePlainText(host).length;
  placeCaretAt(host, codeUnit);
}

/** 本文の UTF-16 位置に、折りたたんだキャレットを置く。 */
function placeCaretAt(host: HTMLElement, codeUnit: number) {
  const doc = host.ownerDocument;
  const selection = doc.defaultView?.getSelection();
  if (!selection) return;
  const point = domPointIn(host, codeUnit);
  const range = doc.createRange();
  range.setStart(point.node, point.offset);
  range.collapse(true);
  selection.removeAllRanges();
  selection.addRange(range);
  host.focus({ preventScroll: true });
}

function isFormField(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLTextAreaElement ||
    target instanceof HTMLInputElement ||
    target instanceof HTMLSelectElement
  );
}

/** 本文以外にあるフォーカスを、方向の側の本文へ移す。 */
function moveFocusToText(
  root: HTMLElement,
  target: EventTarget | null,
  direction: -1 | 1,
) {
  const nodes = [
    ...root.querySelectorAll<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`),
  ].filter((node) => node.isContentEditable);
  const first = nodes[0];
  if (!first) return;
  const article =
    target instanceof Element ? target.closest("[data-segment]") : null;
  const own = article?.querySelector<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`);
  const index = own ? nodes.indexOf(own) : -1;
  if (index < 0) {
    placeCaret(first, "start");
    return;
  }
  if (direction < 0) {
    const previous = nodes[index - 1];
    placeCaret(previous ?? own ?? first, previous ? "end" : "start");
    return;
  }
  placeCaret(own ?? first, "start");
}

/**
 * Shift+←→ で発話の端を越えるとき、選択を隣の発話の 1 文字目（前なら最後の文字）まで伸ばす。
 * 選択が発話をまたぐと、本文側の選択（useCrossSelection）に切り替わる。
 */
function extendAcrossEdge(
  event: KeyboardEvent<HTMLElement>,
  host: HTMLElement,
  select: CrossSelect,
): boolean {
  if (!event.shiftKey || event.ctrlKey || event.metaKey || event.altKey) {
    return false;
  }
  const forward = event.key === "ArrowRight";
  if (!forward && event.key !== "ArrowLeft") return false;
  if (event.nativeEvent.isComposing) return false;
  const selection = host.ownerDocument.getSelection();
  if (!selection?.focusNode || !selection.anchorNode) return false;
  const point = pointFromDom(selection.focusNode, selection.focusOffset);
  const own = host.getAttribute(SEGMENT_TEXT_ATTR);
  if (!point || point.segmentId !== own) return false;
  const length = editablePlainText(host).length;
  if (forward ? point.codeUnit !== length : point.codeUnit !== 0) return false;
  const root = host.closest("section");
  const nodes = [
    ...(root?.querySelectorAll<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`) ?? []),
  ];
  const next = nodes[nodes.indexOf(host) + (forward ? 1 : -1)];
  if (!next) return false;
  const walker = host.ownerDocument.createTreeWalker(next, NodeFilter.SHOW_TEXT);
  const texts: Text[] = [];
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    if (!n.parentElement?.closest(`[${NON_TEXT_ATTR}]`) && (n as Text).length) {
      texts.push(n as Text);
    }
  }
  const target = forward ? texts[0] : texts.at(-1);
  if (!target) return false;
  event.preventDefault();
  // 本文側（onBodyKeyDown）でもう 1 文字伸ばさないよう、ここで止める。
  event.stopPropagation();
  select(
    { node: selection.anchorNode, offset: selection.anchorOffset },
    { node: target, offset: forward ? 1 : target.length - 1 },
  );
  return true;
}

type CrossSelect = ReturnType<typeof useCrossSelection>["select"];

/** 上下キーで伸ばした選択が別の発話に届いたら、本文側の選択に切り替える。 */
function adoptCrossSelection(host: HTMLElement, select: CrossSelect) {
  const selection = host.ownerDocument.getSelection();
  if (!selection?.anchorNode || !selection.focusNode) return;
  const a = selection.anchorNode;
  const f = selection.focusNode;
  const hostOf = (n: Node) =>
    (n instanceof Element ? n : n.parentElement)?.closest(
      `[${SEGMENT_TEXT_ATTR}]`,
    );
  if (hostOf(a) === hostOf(f)) return;
  select(
    { node: a, offset: selection.anchorOffset },
    { node: f, offset: selection.focusOffset },
  );
}

/**
 * 未確定の入力を確定する関数を置き場へ入れ、外す関数を返す。
 * どちらも発話が消えるまで残る。部品の中で作ると、発話が現れたときの文書全体を抱え込み、
 * 発話が増えるほどメモリを使う（3 時間の文字起こしで数百 MB）ので、部品の外で作る。
 */
function registerDraft(
  drafts: Map<string, () => Promise<boolean>>,
  segmentId: string,
  latest: RefObject<() => Promise<boolean>>,
): () => void {
  const commit = () => latest.current();
  drafts.set(segmentId, commit);
  return () => {
    if (drafts.get(segmentId) === commit) drafts.delete(segmentId);
  };
}

/**
 * 発話本文。クリックでその位置にキャレットを置き、ドラッグで範囲を選ぶ。
 * Enter で確定、Esc で編集開始時の本文へ戻す。操作ボタンは出さない。
 */
function SegmentText({
  segment,
  runs,
  editable,
  suggestions,
  caretGoal,
  onCommit,
  onDirty,
  onActivate,
  onJoin,
  crossSelect,
  drafts,
}: {
  /** 未確定の入力を確定する関数の置き場（発話の id ごと）。 */
  drafts: Map<string, () => Promise<boolean>>;
  crossSelect: CrossSelect;
  /** 先頭の Backspace・末尾の Delete で隣と結合する。未確定の入力があれば text に渡す。 */
  onJoin: (segment: SegmentView, direction: -1 | 1, text: string | null) => void;
  segment: SegmentView;
  runs: ReturnType<typeof markedTextRuns>;
  editable: boolean;
  suggestions: SuggestionUi;
  caretGoal: CaretGoal;
  onCommit: (segment: SegmentView, text: string) => Promise<boolean>;
  onDirty: (segmentId: string, dirty: boolean) => void;
  onActivate: (segmentId: string) => void;
}) {
  const ref = useRef<HTMLSpanElement>(null);
  const dirty = useRef(false);
  const pending = useRef<string | null>(null);
  const runsRef = useRef(runs);
  const suggestionsRef = useRef(suggestions);
  const onCommitRef = useRef(onCommit);
  const onDirtyRef = useRef(onDirty);
  const onJoinRef = useRef(onJoin);
  onJoinRef.current = onJoin;
  runsRef.current = runs;
  suggestionsRef.current = suggestions;
  onCommitRef.current = onCommit;
  onDirtyRef.current = onDirty;

  const restore = () => {
    const host = ref.current;
    if (!host) return;
    pending.current = null;
    dirty.current = false;
    onDirtyRef.current(segment.id, false);
    paintTextRuns(host, segment, runsRef.current, suggestionsRef.current);
  };

  useLayoutEffect(() => {
    const host = ref.current;
    if (!host) return;
    if (pending.current !== null) {
      if (segment.text !== pending.current) return;
      pending.current = null;
      dirty.current = false;
      onDirtyRef.current(segment.id, false);
    } else if (dirty.current) {
      return;
    } else if (
      (host === host.ownerDocument.activeElement ||
        host.contains(host.ownerDocument.activeElement)) &&
      editablePlainText(host) === segment.text
    ) {
      return;
    }
    paintTextRuns(host, segment, runs, suggestionsRef.current);
  }, [segment, runs]);

  /** 未確定の入力を確定する。変わっていなければ何もしない。 */
  const commitDraft = async () => {
    const host = ref.current;
    if (!host) return true;
    const next = editablePlainText(host);
    if (next === segment.text) {
      dirty.current = false;
      onDirtyRef.current(segment.id, false);
      return true;
    }
    pending.current = next;
    const ok = await onCommitRef.current(segment, next);
    if (!ok) pending.current = null;
    return ok;
  };
  const commitDraftRef = useRef(commitDraft);
  commitDraftRef.current = commitDraft;
  useEffect(
    () => registerDraft(drafts, segment.id, commitDraftRef),
    [drafts, segment.id],
  );

  const moveCaret = (step: -1 | 1) => {
    const host = ref.current;
    if (!host) return false;
    const root = host.closest("section");
    const nodes = [
      ...(root?.querySelectorAll<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`) ?? []),
    ].filter((node) => node.isContentEditable);
    const index = nodes.indexOf(host);
    const next = nodes[index + step];
    if (!next) return false;
    // 発話の境目は 1 つの位置として扱う（本文の続きのように、1 回で隣の 1 文字ぶん進む）。
    const text = editablePlainText(next);
    const parts = graphemes(text);
    const codeUnit =
      step > 0 ? (parts[0]?.length ?? 0) : text.length - (parts.at(-1)?.length ?? 0);
    placeCaretAt(next, codeUnit);
    return true;
  };

  return (
    <span
      ref={ref}
      {...{ [SEGMENT_TEXT_ATTR]: segment.id }}
      className={styles.text}
      contentEditable={editable}
      suppressContentEditableWarning
      spellCheck={false}
      title={segment.locked ? "再認識中のため編集できません" : undefined}
      onMouseDown={() => {
        caretGoal.x = null;
      }}
      onFocus={() => onActivate(segment.id)}
      onInput={(event) => {
        const next = editablePlainText(event.currentTarget);
        const changed = next !== segment.text;
        dirty.current = changed;
        onDirtyRef.current(segment.id, changed);
      }}
      onPaste={(event) => {
        if (!editable) return;
        event.preventDefault();
        const text = event.clipboardData
          .getData("text/plain")
          .replaceAll(/\r?\n/g, "");
        event.currentTarget.ownerDocument.execCommand(
          "insertText",
          false,
          text,
        );
      }}
      onKeyDown={(event) => {
        const host = event.currentTarget;
        if (extendAcrossEdge(event, host, crossSelect)) return;
        const selection = host.ownerDocument.defaultView?.getSelection();
        const collapsed = Boolean(selection?.isCollapsed);
        const point =
          selection?.focusNode == null
            ? null
            : pointFromDom(selection.focusNode, selection.focusOffset);
        const inThis =
          point?.segmentId === segment.id && collapsed;
        const length = editablePlainText(host).length;
        const action = decideEditKey({
          surface: "segment",
          key: event.key,
          shiftKey: event.shiftKey,
          altKey: event.altKey,
          ctrlKey: event.ctrlKey,
          metaKey: event.metaKey,
          composing: event.nativeEvent.isComposing,
          hasRange: !collapsed,
          inSegmentText: true,
          inField: false,
          typing: true,
          readOnly: !editable,
          shortcut: "none",
          atStart: Boolean(inThis && point?.codeUnit === 0),
          atEnd: Boolean(inThis && point?.codeUnit === length),
          keyCode: event.keyCode,
        });
        if (action.type === "commit") {
          event.preventDefault();
          void commitDraft();
          return;
        }
        if (action.type === "restore") {
          event.preventDefault();
          restore();
          return;
        }
        if (action.type === "vertical") {
          event.preventDefault();
          moveCaretVertically(
            host,
            action.direction,
            action.extend,
            caretGoal,
          );
          if (action.extend) {
            adoptCrossSelection(host, crossSelect);
            event.stopPropagation();
          }
          return;
        }
        caretGoal.x = null;
        if (action.type === "join") {
          event.preventDefault();
          const text = editablePlainText(host);
          onJoinRef.current(
            segment,
            action.direction,
            text === segment.text ? null : text,
          );
          return;
        }
        if (action.type === "cross-segment") {
          if (moveCaret(action.step)) event.preventDefault();
        }
      }}
    />
  );
}

/** 段落・発話の部品から呼ぶ本文の操作。 */
interface TranscriptActions {
  commitText: (segment: SegmentView, text: string) => Promise<boolean>;
  join: (segment: SegmentView, direction: -1 | 1, text: string | null) => void;
  noteDirty: (segmentId: string, dirty: boolean) => void;
  activate: (segmentId: string) => void;
  editNote: (segmentId: string) => void;
  selectParagraph: (segmentIds: readonly string[], event: MouseEvent) => void;
  startNameEdit: (paragraphId: string) => void;
  renameParagraph: (
    segmentIds: string[],
    original: string | null | "mixed",
    name: string,
  ) => void;
  finishNameEdit: (firstSegmentId: string | undefined) => void;
}

/**
 * 呼ぶたびに最新の処理へ取り次ぐ、変わらない操作の組。
 * 部品の中で作ると最初の文書を抱え込むので、部品の外で作る（registerDraft と同じ）。
 */
function stableActions(
  latest: RefObject<TranscriptActions | null>,
): TranscriptActions {
  return {
    commitText: async (...args) => (await latest.current?.commitText(...args)) ?? false,
    join: (...args) => latest.current?.join(...args),
    noteDirty: (...args) => latest.current?.noteDirty(...args),
    activate: (...args) => latest.current?.activate(...args),
    editNote: (...args) => latest.current?.editNote(...args),
    selectParagraph: (...args) => latest.current?.selectParagraph(...args),
    startNameEdit: (...args) => latest.current?.startNameEdit(...args),
    renameParagraph: (...args) => latest.current?.renameParagraph(...args),
    finishNameEdit: (...args) => latest.current?.finishNameEdit(...args),
  };
}

/** 発話 1 つ。発話の内容と見た目に関わる値が変わったときだけ描き直す。 */
const TranscriptSegment = memo(function TranscriptSegment({
  segment,
  names,
  spaced,
  isSelected,
  isCurrent,
  showReplaced,
  readOnly,
  silentGone,
  suggestionUi,
  caretGoal,
  crossSelect,
  drafts,
  actions,
}: {
  segment: SegmentView;
  names: ReadonlyMap<string, string>;
  spaced: boolean;
  isSelected: boolean;
  isCurrent: boolean;
  showReplaced: boolean;
  readOnly: boolean;
  silentGone: ReadonlySet<string>;
  suggestionUi: SuggestionUi;
  caretGoal: CaretGoal;
  crossSelect: CrossSelect;
  drafts: Map<string, () => Promise<boolean>>;
  actions: TranscriptActions;
}) {
  const classes = [
    styles.segment,
    spaced ? styles.spaced : "",
    segment.locked ? styles.locked : "",
    segment.editProtected ? styles.protected : "",
    showReplaced ? styles.replaced : "",
    isSelected ? styles.selected : "",
    isCurrent ? styles.current : "",
  ]
    .filter(Boolean)
    .join(" ");
  const suggestions = segment.suggestions.filter(
    (item) => !silentGone.has(item.id),
  );
  // 覚えておかずに毎回作る: キャレットが外れたときの描き直し（SegmentText の効果）がこれを合図にする。
  const textRuns = markedTextRuns(segment, names, suggestions);
  return (
    <span
      id={`segment-${segment.id}`}
      className={classes}
      data-segment={segment.id}
    >
      <SegmentText
        segment={segment}
        runs={textRuns}
        editable={!readOnly && !segment.locked}
        suggestions={suggestionUi}
        caretGoal={caretGoal}
        crossSelect={crossSelect}
        drafts={drafts}
        onCommit={actions.commitText}
        onDirty={actions.noteDirty}
        onJoin={actions.join}
        onActivate={actions.activate}
      />
      {segment.reviewed && (
        <span
          className={styles.reviewedMark}
          title="校正済み（Ctrl+Enter で外す）"
          aria-label="校正済み"
          {...{ [NON_TEXT_ATTR]: "" }}
        >
          ✓
        </span>
      )}
      {segment.note && (
        <button
          type="button"
          className={styles.noteMark}
          tabIndex={-1}
          title={`メモ: ${segment.note}（押すと直せます。Alt+N）`}
          aria-label={`メモ: ${segment.note}`}
          {...{ [NON_TEXT_ATTR]: "" }}
          onClick={() => actions.editNote(segment.id)}
        >
          ※
        </button>
      )}
      {segment.locked && (
        <span
          className={styles.lockReason}
          {...{ [NON_TEXT_ATTR]: "" }}
        >
          再認識でロック
        </span>
      )}
    </span>
  );
});

/** 段落 1 つ（見出し・話者名・発話）。 */
const TranscriptParagraph = memo(function TranscriptParagraph({
  paragraph,
  names,
  speakers,
  colors,
  showSpeakers,
  readOnly,
  editingName,
  selected,
  currentSegmentId,
  hiddenAutoReplace,
  silentGone,
  suggestionUi,
  caretGoal,
  crossSelect,
  drafts,
  actions,
}: {
  paragraph: Paragraph;
  names: ReadonlyMap<string, string>;
  speakers: DocumentView["speakers"];
  colors: ReturnType<typeof speakerColorIndex>;
  showSpeakers: boolean;
  readOnly: boolean;
  /** 名前欄を開いている。 */
  editingName: boolean;
  selected: ReadonlySet<string>;
  /** キャレットのある発話（この段落に無ければ null）。 */
  currentSegmentId: string | null;
  hiddenAutoReplace: ReadonlySet<string>;
  silentGone: ReadonlySet<string>;
  suggestionUi: SuggestionUi;
  caretGoal: CaretGoal;
  crossSelect: CrossSelect;
  drafts: Map<string, () => Promise<boolean>>;
  actions: TranscriptActions;
}) {
  const ids = paragraph.segments.map((segment) => segment.id);
  const paragraphSelected = ids.every((id) => selected.has(id));
  return (
    <div
      className={[
        styles.paragraph,
        editingName ? styles.paragraphEditing : "",
      ]
        .filter(Boolean)
        .join(" ")}
      data-paragraph={paragraph.id}
    >
      {paragraph.heading && (
        <button
          type="button"
          className={styles.heading}
          tabIndex={-1}
          title="見出し（押すと直せます。Alt+N）"
          {...{ [NON_TEXT_ATTR]: "" }}
          onClick={() => actions.editNote(paragraph.segments[0]!.id)}
        >
          {paragraph.heading}
        </button>
      )}
      {showSpeakers && editingName && (
        <span className={styles.speakerLabel} {...{ [NON_TEXT_ATTR]: "" }}>
          <SpeakerNameEditor
            initial={
              typeof paragraph.speakerId === "string" &&
              paragraph.speakerId !== "mixed"
                ? paragraph.label
                : ""
            }
            speakers={speakers}
            colors={colors}
            onCommit={(name) => {
              actions.renameParagraph(ids, paragraph.speakerId, name);
              actions.finishNameEdit(ids[0]);
            }}
            onCancel={() => actions.finishNameEdit(ids[0])}
          />
        </span>
      )}
      {showSpeakers && !editingName && (
        <button
          type="button"
          title={
            readOnly
              ? undefined
              : "押すと名前を直せます（F2）。Ctrl・Shift で発話を選ぶ"
          }
          className={styles.speakerLabel}
          tabIndex={-1}
          aria-pressed={paragraphSelected}
          aria-label={`${paragraph.label} の段落を選択`}
          {...{ [NON_TEXT_ATTR]: "" }}
          onClick={(e) => {
            actions.selectParagraph(ids, e);
            if (!readOnly && !(e.ctrlKey || e.metaKey || e.shiftKey)) {
              actions.startNameEdit(paragraph.id);
            }
          }}
        >
          <span
            className={styles.speaker}
            style={
              typeof paragraph.speakerId === "string" &&
              colors.has(paragraph.speakerId)
                ? {
                    color: `var(--speaker-${colors.get(paragraph.speakerId)})`,
                  }
                : undefined
            }
          >
            {paragraph.label}
          </span>
          <span className={styles.speakerSep} aria-hidden>
            {" : "}
          </span>
        </button>
      )}
      <div className={styles.paragraphText}>
        {paragraph.segments.map((segment, index) => (
          <TranscriptSegment
            key={segment.id}
            segment={segment}
            names={names}
            spaced={Boolean(paragraph.spaceBefore[index])}
            isSelected={selected.has(segment.id)}
            isCurrent={segment.id === currentSegmentId}
            showReplaced={
              Boolean(segment.autoReplaced) && !hiddenAutoReplace.has(segment.id)
            }
            readOnly={readOnly}
            silentGone={silentGone}
            suggestionUi={suggestionUi}
            caretGoal={caretGoal}
            crossSelect={crossSelect}
            drafts={drafts}
            actions={actions}
          />
        ))}
      </div>
    </div>
  );
});

export interface TranscriptProps {
  document: DocumentView | null;
  partial: PartialView | null;
  /** Partial の文字送りの速さ（文字/秒、0 は送らない, UX-15）。 */
  partialRate?: number;
  /** 本文の行間（倍率）。段落のあいだも合わせて広がる。⚙ › 表示。 */
  lineHeight?: number;
  readOnly?: boolean;
  focusSegmentId?: string | null;
  /** FinalCommitted 追従。利用者がスクロールしたら親が clear する。 */
  followSegmentId?: string | null;
  onUserScrollTranscript?: () => void;
  onActiveSegment?: (segmentId: string | null) => void;
  /** 見出し・メモを直す（見出し・※ を押したとき）。 */
  onEditNote?: (segmentId: string) => void;
  onCommand: (command: Command) => Promise<CommandResult>;
  /** 見出しの右の操作（録音・再生・速度・音量）。 */
  headerActions?: ReactNode;
  /** 下の帯の左（再生位置・再生状態）。 */
  footerStart?: ReactNode;
  /** 見出し（保存中は「保存中は編集不可」を添える）。 */
  title?: string;
  /** 本文の上に出す案内（保存中・保存の結果）。 */
  banner?: ReactNode;
  /** 確定していない下書きの有無が変わった。 */
  onEditingChange?: (editing: boolean) => void;
  /** 未確定の入力をすべて確定する関数を渡す（元に戻すの前に使う）。断られたら false。 */
  commitDraftsRef?: RefObject<(() => Promise<boolean>) | null>;
  /** 段落頭の名前（Ctrl・Shift＋クリック）で選んだ発話（ショートカットの対象, 親が持つ）。 */
  selectedSegments?: ReadonlySet<string>;
  onSelectedSegmentsChange?: (next: Set<string>) => void;
  /** 段落頭の名前欄で話者名を確定した（v3.0 §3.2）。 */
  onRenameParagraph?: (
    segmentIds: string[],
    original: string | null | "mixed",
    name: string,
  ) => void;
  /** その発話の段落の名前欄を開く（F2）。nonce が変わるたびに開く。 */
  nameEditRequest?: { segmentId: string; nonce: number } | null;
  /** 段落頭に話者を出す（Ctrl+Space のメニューで切り替える）。 */
  showSpeakers?: boolean;
}

const NO_SELECTION: ReadonlySet<string> = new Set();

/** Editor / Transcript（APP-04 編集・分割・結合・話者・提案）。 */
export function Transcript({
  document,
  partial,
  partialRate = DEFAULT_PARTIAL_RATE,
  lineHeight = DEFAULT_LINE_HEIGHT,
  readOnly = false,
  focusSegmentId = null,
  followSegmentId = null,
  onUserScrollTranscript,
  onEditNote,
  onActiveSegment,
  onCommand,
  headerActions,
  footerStart,
  title,
  banner,
  onEditingChange,
  commitDraftsRef,
  selectedSegments = NO_SELECTION,
  onSelectedSegmentsChange,
  onRenameParagraph,
  nameEditRequest,
  showSpeakers = true,
}: TranscriptProps) {
  const names = useMemo(
    () =>
      new Map((document?.speakers ?? []).map((s) => [s.id, s.name] as const)),
    [document?.speakers],
  );
  const [hiddenAutoReplace, setHiddenAutoReplace] = useState<Set<string>>(
    () => new Set(),
  );
  const selected = selectedSegments;
  const setSelected = (next: Set<string>) => onSelectedSegmentsChange?.(next);
  /** 名前欄を編集中の段落。 */
  const [editingParagraph, setEditingParagraph] = useState<string | null>(null);
  const actionHandlers = useRef<TranscriptActions | null>(null);
  const [actions] = useState(() => stableActions(actionHandlers));
  const [currentSegmentId, setCurrentSegmentId] = useState<string | null>(
    null,
  );
  const caretGoal = useRef<CaretGoal>({ x: null }).current;
  const [silentGone, setSilentGone] = useState<Set<string>>(() => new Set());
  const [openSuggestion, setOpenSuggestion] = useState<{
    segmentId: string;
    top: number;
    left: number;
  } | null>(null);
  const suggestionHideTimer = useRef<number | null>(null);
  const suggestionUi = useRef({
    show: (_segmentId: string, _element: HTMLElement) => {},
    hide: () => {},
    cancelHide: () => {},
  });
  suggestionUi.current.show = (segmentId, element) => {
    if (suggestionHideTimer.current !== null) {
      window.clearTimeout(suggestionHideTimer.current);
      suggestionHideTimer.current = null;
    }
    const rect = element.getBoundingClientRect();
    const width = 220;
    const left = Math.max(
      8,
      Math.min(rect.left, window.innerWidth - width - 8),
    );
    const estimated = 80;
    const below = rect.bottom + 4;
    const top =
      below + estimated > window.innerHeight && rect.top > estimated
        ? Math.max(8, rect.top - estimated)
        : below;
    setOpenSuggestion({ segmentId, top, left });
  };
  suggestionUi.current.hide = () => {
    if (suggestionHideTimer.current !== null) {
      window.clearTimeout(suggestionHideTimer.current);
    }
    suggestionHideTimer.current = window.setTimeout(() => {
      setOpenSuggestion(null);
    }, 160);
  };
  suggestionUi.current.cancelHide = () => {
    if (suggestionHideTimer.current !== null) {
      window.clearTimeout(suggestionHideTimer.current);
      suggestionHideTimer.current = null;
    }
  };
  const bodyRef = useRef<HTMLDivElement | null>(null);
  const crossSelection = useCrossSelection(bodyRef);
  const pendingCaret = useRef<{
    token: object;
    kind: "after" | "offset";
    segmentId: string;
    codeUnit: number;
    nextIdBefore: string | null;
    textLengthBefore: number;
  } | null>(null);
  /** 選択の置き換えが文書に届くまでに打たれた文字（待っていなければ null）。 */
  const typedAhead = useRef<string | null>(null);
  const dirtyIds = useRef(new Set<string>());
  // 親から毎回新しく渡る関数は ref に置き、メモした本文の一覧からも最新を呼ぶ。
  const latest = useRef({ onCommand, onActiveSegment, onEditNote });
  latest.current = { onCommand, onActiveSegment, onEditNote };
  const docRef = useRef(document);
  docRef.current = document;
  const showSpeakersRef = useRef(showSpeakers);
  showSpeakersRef.current = showSpeakers;
  /** 文書の版が target 以上になるのを待つ（コマンドの結果は文書の更新で届く）。 */
  const documentAtLeast = async (target: number) => {
    for (let i = 0; i < 40; i += 1) {
      const doc = docRef.current;
      if (doc && doc.docRevision >= target) return doc;
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
    return null;
  };
  const onEditingChangeRef = useRef(onEditingChange);
  onEditingChangeRef.current = onEditingChange;
  const drafts = useRef(new Map<string, () => Promise<boolean>>()).current;
  useEffect(() => {
    if (!commitDraftsRef) return undefined;
    commitDraftsRef.current = async () => {
      for (const id of [...dirtyIds.current]) {
        const commit = drafts.get(id);
        const revision = docRef.current?.docRevision ?? 0;
        if (!commit) continue;
        if (!(await commit())) return false;
        // 次の確定と「元に戻す」は、この確定が文書に入ってから送る。
        if (dirtyIds.current.has(id)) await documentAtLeast(revision + 1);
      }
      return true;
    };
    return () => {
      commitDraftsRef.current = null;
    };
  });

  // 発話がアクティブになったら（キャレットが別の発話へ移ったら）、その発話を表示範囲の中央へ送る。
  // マウスを押しているあいだ（範囲選択のドラッグ中）は動かさず、離したときに選択が無ければ送る。
  const lastCentered = useRef<string | null>(null);
  const pointerDown = useRef(false);
  const pendingCenter = useRef<string | null>(null);
  const centerActive = (segmentId: string) => {
    if (lastCentered.current === segmentId) return;
    if (pointerDown.current) {
      pendingCenter.current = segmentId;
      return;
    }
    lastCentered.current = segmentId;
    // キャレットの移動（↑↓）が続けて「最寄りへスクロール」するので、その後で中央へ送る。
    window.requestAnimationFrame(() => {
      if (lastCentered.current === segmentId) centerSegment(segmentId, bodyRef.current);
    });
  };
  const centerActiveRef = useRef(centerActive);
  centerActiveRef.current = centerActive;
  useEffect(() => {
    const down = (event: PointerEvent) => {
      if (event.button === 0) pointerDown.current = true;
    };
    const up = () => {
      pointerDown.current = false;
      const id = pendingCenter.current;
      pendingCenter.current = null;
      if (id && window.getSelection()?.isCollapsed !== false) centerActiveRef.current(id);
    };
    window.addEventListener("pointerdown", down, true);
    window.addEventListener("pointerup", up, true);
    window.addEventListener("pointercancel", up, true);
    return () => {
      window.removeEventListener("pointerdown", down, true);
      window.removeEventListener("pointerup", up, true);
      window.removeEventListener("pointercancel", up, true);
    };
  }, []);

  useEffect(() => {
    if (!focusSegmentId) return;
    const el = window.document.getElementById(`segment-${focusSegmentId}`);
    // タイムラインなどから移ったとき: 中央へ送り（端ではいちばん近い位置）、フォーカスする。
    if (centerSegment(focusSegmentId, bodyRef.current)) lastCentered.current = focusSegmentId;
    pendingCenter.current = null;
    // 移った発話の先頭にキャレットを置き、そのまま打てるようにする。
    const host = el?.querySelector<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`);
    if (host?.isContentEditable) {
      crossSelection.exit();
      placeCaret(host, "start");
    } else if (el) {
      // 編集できない発話（読み取り専用・再認識中）も、アクティブにして発話へフォーカスを置く。
      if (!el.hasAttribute("tabindex")) el.tabIndex = -1;
      el.focus({ preventScroll: true });
      setCurrentSegmentId(focusSegmentId);
      latest.current.onActiveSegment?.(focusSegmentId);
    }
  }, [focusSegmentId]);

  useEffect(() => {
    if (!followSegmentId) return;
    const el = window.document.getElementById(`segment-${followSegmentId}`);
    el?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [followSegmentId]);

  useLayoutEffect(() => {
    const pending = pendingCaret.current;
    const root = bodyRef.current;
    if (!pending || !document || !root) return;
    let hostId: string | undefined;
    if (pending.kind === "after") {
      const index = document.segments.findIndex(
        (item) => item.id === pending.segmentId,
      );
      const next = index >= 0 ? document.segments[index + 1] : undefined;
      if (!next || next.id === pending.nextIdBefore) return;
      hostId = next.id;
    } else {
      const segment = document.segments.find(
        (item) => item.id === pending.segmentId,
      );
      if (!segment || segment.text.length === pending.textLengthBefore) {
        return;
      }
      hostId = segment.id;
    }
    const host = root.querySelector<HTMLElement>(
      `[${SEGMENT_TEXT_ATTR}="${CSS.escape(hostId)}"]`,
    );
    if (!host) return;
    pendingCaret.current = null;
    const typed = typedAhead.current;
    typedAhead.current = null;
    if (typed !== null) crossSelection.exit();
    if (pending.kind === "after") placeCaret(host, "start");
    else placeCaretAt(host, pending.codeUnit);
    if (typed) host.ownerDocument.execCommand("insertText", false, typed);
  }, [document]);

  // 話者の変更などで発話が別の段落へ移ると、その要素は作り直されてフォーカスが外れる。
  // 直前のキャレット（発話と位置）を覚えておき、作り直された発話へ戻す。
  const lastCaret = useRef<{ segmentId: string; codeUnit: number } | null>(null);
  const lostHost = useRef<Element | null>(null);
  useEffect(() => {
    const root = bodyRef.current;
    if (!root) return;
    const onSelection = () => {
      const selection = window.getSelection();
      if (!selection?.focusNode || !selection.isCollapsed) return;
      if (!root.contains(selection.focusNode)) return;
      const point = pointFromDom(selection.focusNode, selection.focusOffset);
      if (point) lastCaret.current = point;
    };
    const onFocusOut = (event: FocusEvent) => {
      if (event.relatedTarget) return;
      const target = event.target;
      if (target instanceof Element && target.hasAttribute(SEGMENT_TEXT_ATTR)) {
        lostHost.current = target;
      }
    };
    window.document.addEventListener("selectionchange", onSelection);
    root.addEventListener("focusout", onFocusOut);
    return () => {
      window.document.removeEventListener("selectionchange", onSelection);
      root.removeEventListener("focusout", onFocusOut);
    };
  }, []);
  useLayoutEffect(() => {
    const lost = lostHost.current;
    if (!lost) return;
    lostHost.current = null;
    const point = lastCaret.current;
    const active = window.document.activeElement;
    if (lost.isConnected || !point) return;
    if (active && active !== window.document.body) return;
    const host = bodyRef.current?.querySelector<HTMLElement>(
      `[${SEGMENT_TEXT_ATTR}="${CSS.escape(point.segmentId)}"]`,
    );
    if (host) placeCaretAt(host, point.codeUnit);
  });

  const clearAutoReplaceHints = () => {
    setHiddenAutoReplace(new Set());
  };

  const noteDirty = (segmentId: string, isDirty: boolean) => {
    const ids = dirtyIds.current;
    if (isDirty) ids.add(segmentId);
    else ids.delete(segmentId);
    onEditingChangeRef.current?.(ids.size > 0);
    const el = window.document.getElementById(`segment-${segmentId}`);
    if (el) {
      if (isDirty) el.dataset.dirty = "";
      else delete el.dataset.dirty;
    }
    const editingClass = styles.editing;
    if (!editingClass) return;
    window.document
      .getElementById(`segment-${segmentId}`)
      ?.classList.toggle(editingClass, isDirty);
  };

  const commitText = async (segment: SegmentView, text: string) => {
    // 全文置換は文字ごとの時刻・話者を失うので、いまの本文との差分だけを送る。
    const ops = minimalSegmentOps(segment.id, segment.text, text);
    if (!document || ops.length === 0) return true;
    const result = await latest.current.onCommand({
      type: "CommitSegmentEdit",
      baseDocRevision: document.docRevision,
      ops,
    });
    if (result.status === "rejected") return false;
    clearAutoReplaceHints();
    return true;
  };

  /**
   * 表示中の本文で、Segment をまたいだ選択への削除・入力・貼り付け・切り取り（UX-04）。
   * 1 つの TextOp にまとめて送るので、確定・Undo は 1 単位。隣の Segment は自動で結合しない。
   */
  const currentSelectionSpan = () => {
    const selection = window.getSelection();
    if (!document || !selection || selection.rangeCount === 0) return null;
    if (!selection.anchorNode || !selection.focusNode) return null;
    const anchor = pointFromDom(selection.anchorNode, selection.anchorOffset);
    const focus = pointFromDom(selection.focusNode, selection.focusOffset);
    if (!anchor || !focus) return null;
    return selectionSpan(document.segments, anchor, focus);
  };

  const inSegmentText = (target: EventTarget | null) =>
    target instanceof HTMLElement &&
    Boolean(target.closest(`[${SEGMENT_TEXT_ATTR}]`));

  const editSelection = async (
    text: string,
    span?: TextSpan | null,
    baseRevision?: number,
  ) => {
    if (!document || readOnly) return false;
    const range = span ?? currentSelectionSpan();
    if (!range) return false;
    const ids = new Set(segmentsInSpan(document.segments, range));
    if (document.segments.some((s) => ids.has(s.id) && s.locked)) return false;
    clearAutoReplaceHints();
    // 文書が更新されると DOM の選択は別の範囲を指す。結果を待たずに外し、続きの入力が
    // その範囲を消さないようにする。続きは溜めておき、置き換えた文字の後ろへ入れる。
    const selection = window.getSelection();
    const selected =
      selection && selection.rangeCount > 0 ? selection.getRangeAt(0).cloneRange() : null;
    selection?.removeAllRanges();
    const first = document.segments.find((s) => s.id === range.start.segmentId);
    const token = {};
    typedAhead.current = "";
    pendingCaret.current = {
      token,
      kind: "offset",
      segmentId: range.start.segmentId,
      codeUnit:
        graphemes(first?.text ?? "").slice(0, range.start.offset).join("").length +
        text.replaceAll(/\r?\n/g, "").length,
      nextIdBefore: null,
      textLengthBefore: -1,
    };
    const result = await latest.current.onCommand({
      type: "CommitSegmentEdit",
      // 範囲を取った時点の版（IME の変換中に届いた更新の上に、ずれた位置で書かない, S3-002）。
      // コアはこの版に対して編集し、最新の文書へ重ねる（重ならなければ拒否する）。
      baseDocRevision: baseRevision ?? document.docRevision,
      ops: [spanEditOp(range, text)],
    });
    if (result.status === "rejected") {
      if (pendingCaret.current?.token === token) pendingCaret.current = null;
      typedAhead.current = null;
      if (selected) selection?.addRange(selected);
      return true;
    }
    // 発話ごと消えて置く先が無いときは、待つのをやめる。
    await documentAtLeast(document.docRevision + 1);
    if (pendingCaret.current?.token === token) {
      pendingCaret.current = null;
      typedAhead.current = null;
      crossSelection.exit();
    }
    return true;
  };

  /** Segment をまたぐ選択への IME 入力を受ける隠し欄と、その間の選択範囲（UX-04）。 */
  const imeRef = useRef<HTMLTextAreaElement>(null);
  /** 変換を始めたときの選択範囲と、そのときの文書の版。 */
  const imeSpanRef = useRef<{ span: TextSpan; revision: number } | null>(null);
  const finishIme = (text: string) => {
    const started = imeSpanRef.current;
    imeSpanRef.current = null;
    const proxy = imeRef.current;
    if (proxy) proxy.value = "";
    if (started && text !== "") void editSelection(text, started.span, started.revision);
    bodyRef.current?.focus({ preventScroll: true });
  };

  const splitAtCaret = () => {
    if (!document || readOnly) return;
    const selection = window.getSelection();
    if (!selection?.isCollapsed || !selection.focusNode) return;
    const point = pointFromDom(selection.focusNode, selection.focusOffset);
    if (!point) return;
    const segment = document.segments.find((item) => item.id === point.segmentId);
    if (!segment || segment.locked) return;
    const offset = graphemeOffsetFromCodeUnit(segment.text, point.codeUnit);
    const length = graphemeLength(segment.text);
    if (offset === null) return;
    const index = document.segments.findIndex((item) => item.id === segment.id);
    // 先頭・末尾では発話は分けず、その境目で段落を区切る（末尾なら次の発話から新しい段落）。
    if (offset <= 0 || offset >= length) {
      breakParagraphBefore(offset <= 0 ? index : index + 1);
      return;
    }
    // 分けた後ろ側は別の段落・別の話者にする（複数話者の発話は左右の話者に分ける）。
    const speakers = planSplitSpeakers(
      document.segments,
      index,
      offset,
      length,
      document.speakers.map((speaker) => speaker.id),
    );
    // 同じ話者の段落を区切ったら、段落の残り（後ろの発話）も新しい段落へ移す。
    const tail = speakers?.guessed ? paragraphTail(document.segments, index) : [];
    const token = {};
    pendingCaret.current = {
      token,
      kind: "after",
      segmentId: segment.id,
      codeUnit: 0,
      nextIdBefore: document.segments[index + 1]?.id ?? null,
      textLengthBefore: segment.text.length,
    };
    const base = document.docRevision;
    void latest.current
      .onCommand({
        type: "SplitSegment",
        baseDocRevision: base,
        at: { segmentId: segment.id, offset },
      })
      .then(async (result) => {
        if (pendingCaret.current?.token === token && result.status === "rejected") {
          pendingCaret.current = null;
        }
        if (result.status === "rejected" || !speakers) return;
        const doc = await documentAtLeast(base + 1);
        const left = doc?.segments[index];
        const right = doc?.segments[index + 1];
        if (!doc || left?.id !== segment.id || !right) return;
        let revision = doc.docRevision;
        const assign = async (segmentIds: string[], speakerId: string | null) => {
          const assigned = await latest.current.onCommand({
            type: "AssignSpeaker",
            baseDocRevision: revision,
            target: { kind: "segments", segmentIds },
            speakerId,
          });
          if (assigned.status !== "rejected") revision += 1;
        };
        if (segmentSpeakerKey(left) !== speakers.left) await assign([left.id], speakers.left);
        if (segmentSpeakerKey(right) !== speakers.right || tail.length > 0) {
          await assign([right.id, ...tail], speakers.right);
        }
        if (speakers.guessed) {
          await documentAtLeast(revision);
          openNameEditorFor(right.id);
        }
      });
  };

  /** 見当で決めた話者は、名前欄を開いてすぐ直せるようにする（Enter でそのまま、打てば変更）。 */
  const openNameEditorFor = (segmentId: string) => {
    requestAnimationFrame(() => {
      const el = window.document.getElementById(`segment-${segmentId}`);
      const paragraphId = el?.closest<HTMLElement>("[data-paragraph]")?.dataset.paragraph;
      if (showSpeakersRef.current && paragraphId) {
        setEditingParagraph(paragraphId);
        return;
      }
      const host = el?.querySelector<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`);
      if (host) placeCaretAt(host, 0);
    });
  };

  /** index の発話の前で段落を区切り、段落の残りを別の話者（見当）にする。 */
  const breakParagraphBefore = (index: number) => {
    if (!document) return;
    const plan = planParagraphBreak(
      document.segments,
      index,
      document.speakers.map((speaker) => speaker.id),
    );
    if (!plan) return;
    const base = document.docRevision;
    void latest.current
      .onCommand({
        type: "AssignSpeaker",
        baseDocRevision: base,
        target: { kind: "segments", segmentIds: plan.targets },
        speakerId: plan.speaker,
      })
      .then(async (result) => {
        if (result.status === "rejected") return;
        await documentAtLeast(base + 1);
        openNameEditorFor(plan.targets[0]!);
      });
  };

  /** 発話が掛かるチャンク（2 つ以上なら発話の結合に続けてチャンクも結合する）。 */
  const chunkIdsOf = (chosen: readonly SegmentView[]) =>
    (document?.chunks ?? [])
      .filter((chunk) =>
        chosen.some((segment) => segment.chunkIds.includes(chunk.id)),
      )
      .sort((a, b) => a.start - b.start)
      .map((chunk) => chunk.id);

  /**
   * 先頭の Backspace（-1）・末尾の Delete（1）で隣の発話と結合する（v3.0 §3.3）。
   * 話者は前側の発話のものを採用し、確認は出さない（元に戻すで戻せる）。
   * 未確定の入力があれば先に確定する。
   */
  const joinSegment = async (
    segment: SegmentView,
    direction: -1 | 1,
    text: string | null,
  ) => {
    if (!document || readOnly) return;
    const index = document.segments.findIndex((item) => item.id === segment.id);
    const other = document.segments[index + direction];
    if (index < 0 || !other || other.locked || segment.locked) return;
    const [front, back] = direction < 0 ? [other, segment] : [segment, other];
    let revision = document.docRevision;
    if (text !== null) {
      if (!(await commitText(segment, text))) return;
      revision += 1;
    }
    const frontLength =
      direction < 0 ? front.text.length : (text ?? front.text).length;
    const token = {};
    pendingCaret.current = {
      token,
      kind: "offset",
      segmentId: front.id,
      codeUnit: frontLength,
      nextIdBefore: null,
      textLengthBefore: frontLength,
    };
    const run = latest.current.onCommand;
    const merged = await run({
      type: "MergeSegments",
      baseDocRevision: revision,
      segmentIds: [front.id, back.id],
    });
    if (merged.status === "rejected") {
      if (pendingCaret.current?.token === token) pendingCaret.current = null;
      return;
    }
    revision += 1;
    const chunkIds = chunkIdsOf([front, back]);
    if (chunkIds.length >= 2) {
      const chunks = await run({
        type: "MergeChunks",
        baseDocRevision: revision,
        chunkIds,
      });
      if (chunks.status !== "rejected") revision += 1;
    }
    const speaker = segmentSpeakerKey(front);
    if (speaker !== "mixed" && segmentSpeakerKey(back) !== speaker) {
      await run({
        type: "AssignSpeaker",
        baseDocRevision: revision,
        target: { kind: "segments", segmentIds: [front.id] },
        speakerId: speaker,
      });
    }
  };

  const mergeSelection = () => {
    if (!document || readOnly) return;
    const span = currentSelectionSpan();
    if (!span) return;
    const segmentIds = segmentsInSpan(document.segments, span);
    if (segmentIds.length < 2) return;
    const chosen = document.segments.filter((item) =>
      segmentIds.includes(item.id),
    );
    const first = chosen[0];
    if (!first) return;
    const token = {};
    pendingCaret.current = {
      token,
      kind: "offset",
      segmentId: first.id,
      codeUnit: first.text.length,
      nextIdBefore: null,
      textLengthBefore: first.text.length,
    };
    const chunkIds = chunkIdsOf(chosen);
    void (async () => {
      const merged = await latest.current.onCommand({
        type: "MergeSegments",
        baseDocRevision: document.docRevision,
        segmentIds,
      });
      if (pendingCaret.current?.token === token && merged.status === "rejected") {
        pendingCaret.current = null;
      }
      if (merged.status === "rejected" || chunkIds.length < 2) return;
      await latest.current.onCommand({
        type: "MergeChunks",
        baseDocRevision: document.docRevision + 1,
        chunkIds,
      });
    })();
  };

  const onStructureKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const selection = window.getSelection();
    const action = decideEditKey({
      surface: "transcript-capture",
      key: event.key,
      shiftKey: event.shiftKey,
      altKey: event.altKey,
      ctrlKey: event.ctrlKey,
      metaKey: event.metaKey,
      composing: event.nativeEvent.isComposing,
      hasRange: Boolean(selection && !selection.isCollapsed),
      inSegmentText: inSegmentText(event.target),
      inField: isFormField(event.target),
      typing: inSegmentText(event.target),
      readOnly,
      shortcut: "none",
      atStart: false,
      atEnd: false,
      keyCode: event.keyCode,
    });
    if (action.type !== "split" && action.type !== "merge") return;
    event.preventDefault();
    event.stopPropagation();
    if (action.type === "merge") mergeSelection();
    else splitAtCaret();
  };

  const onBodyKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (selectAllOnKey(event)) return;
    if (crossSelection.collapseOnKey(event)) return;
    if (crossSelection.extendOnKey(event)) return;
    const action = decideEditKey({
      surface: "transcript-body",
      key: event.key,
      shiftKey: event.shiftKey,
      altKey: event.altKey,
      ctrlKey: event.ctrlKey,
      metaKey: event.metaKey,
      composing: event.nativeEvent.isComposing,
      hasRange: false,
      inSegmentText: inSegmentText(event.target),
      inField: isFormField(event.target),
      typing: inSegmentText(event.target),
      readOnly,
      shortcut: "none",
      atStart: false,
      atEnd: false,
      keyCode: event.keyCode,
    });
    if (action.type === "focus-text") {
      event.preventDefault();
      moveFocusToText(event.currentTarget, event.target, action.direction);
      return;
    }
    if (readOnly || inSegmentText(event.target)) return;
    if (event.target instanceof HTMLTextAreaElement) return;
    if (event.target instanceof HTMLInputElement) return;
    if (event.target instanceof HTMLSelectElement) return;
    const step = event.shiftKey ? extendStep(event.key) : null;
    const selection = window.getSelection();
    if (
      step &&
      selection &&
      selection.rangeCount > 0 &&
      currentSelectionSpan()
    ) {
      // 表示中の本文の選択を Segment をまたいで伸ばす。
      event.preventDefault();
      selection.modify("extend", step.direction, step.granularity);
      return;
    }
    if (startsComposition(event.nativeEvent)) {
      // 変換の入力は隠し欄で受け、確定した文字で選択を 1 操作で置き換える。
      const span = currentSelectionSpan();
      const proxy = imeRef.current;
      if (!span || !proxy || !document) return;
      imeSpanRef.current = { span, revision: document.docRevision };
      proxy.focus({ preventScroll: true });
      return;
    }
    if (event.nativeEvent.isComposing) return;
    const printable =
      event.key.length === 1 &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.altKey;
    if (event.key !== "Backspace" && event.key !== "Delete" && !printable) {
      return;
    }
    if (typedAhead.current !== null) {
      event.preventDefault();
      typedAhead.current = printable
        ? typedAhead.current + event.key
        : typedAhead.current.slice(0, -1);
      return;
    }
    if (!currentSelectionSpan()) return;
    event.preventDefault();
    void editSelection(printable ? event.key : "");
  };

  /** Ctrl+A（⌘A）: ページ全体ではなく本文の全文を選ぶ（発話をまたぐ選択になる）。 */
  const selectAllOnKey = (event: KeyboardEvent<HTMLDivElement>): boolean => {
    if (
      event.key.toLowerCase() !== "a" ||
      !(event.ctrlKey || event.metaKey) ||
      event.altKey ||
      event.shiftKey ||
      event.nativeEvent.isComposing ||
      isFormField(event.target) ||
      event.target instanceof HTMLTextAreaElement ||
      event.target instanceof HTMLInputElement
    ) {
      return false;
    }
    const body = event.currentTarget;
    const texts = [...body.querySelectorAll<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`)]
      .flatMap((host) => {
        const walker = host.ownerDocument.createTreeWalker(host, NodeFilter.SHOW_TEXT);
        const out: Text[] = [];
        for (let n = walker.nextNode(); n; n = walker.nextNode()) {
          if (!n.parentElement?.closest(`[${NON_TEXT_ATTR}]`) && (n as Text).length) {
            out.push(n as Text);
          }
        }
        return out;
      });
    const first = texts[0];
    const last = texts.at(-1);
    if (!first || !last) return false;
    event.preventDefault();
    event.stopPropagation();
    crossSelection.select(
      { node: first, offset: 0 },
      { node: last, offset: last.length },
    );
    return true;
  };

  const onBodyPaste = (event: ClipboardEvent<HTMLDivElement>) => {
    if (readOnly || inSegmentText(event.target)) return;
    if (!currentSelectionSpan()) return;
    event.preventDefault();
    void editSelection(event.clipboardData.getData("text/plain"));
  };

  /** 発話をまたいで選んだときのコピーは、話者ごとの段落にする（「話者: 本文」）。 */
  const onBodyCopy = (event: ClipboardEvent<HTMLDivElement>) => {
    if (inSegmentText(event.target) && !currentSelectionSpan()) return;
    const range = currentSelectionSpan();
    if (!range || !document || range.start.segmentId === range.end.segmentId) return;
    event.preventDefault();
    const rate = document.audio?.sampleRate ?? 16_000;
    event.clipboardData.setData(
      "text/plain",
      toSpeakerText(speakerBlocks(document.segments, names, range), rate),
    );
  };

  const onBodyCut = (event: ClipboardEvent<HTMLDivElement>) => {
    if (readOnly || inSegmentText(event.target)) return;
    const range = currentSelectionSpan();
    if (!range || !document) return;
    event.preventDefault();
    event.clipboardData.setData(
      "text/plain",
      spanText(document.segments, range),
    );
    void editSelection("");
  };

  /** 段落頭の話者名を押して、その段落の発話を選ぶ。Ctrl・Shift で追加・解除。 */
  useEffect(() => {
    if (!nameEditRequest || readOnly) return;
    const el = window.document.getElementById(`segment-${nameEditRequest.segmentId}`);
    const paragraphId = el?.closest<HTMLElement>("[data-paragraph]")?.dataset.paragraph;
    if (paragraphId) setEditingParagraph(paragraphId);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [nameEditRequest]);

  /** 名前欄を閉じて、段落の先頭の発話へキャレットを戻す。 */
  const finishNameEdit = (firstSegmentId: string | undefined) => {
    setEditingParagraph(null);
    setSelected(new Set());
    if (!firstSegmentId) return;
    requestAnimationFrame(() => {
      const host = bodyRef.current?.querySelector<HTMLElement>(
        `[${SEGMENT_TEXT_ATTR}="${CSS.escape(firstSegmentId)}"]`,
      );
      if (host && window.document.activeElement === window.document.body) {
        placeCaret(host, "start");
      }
    });
  };

  const selectParagraph = (segmentIds: readonly string[], event: MouseEvent) => {
    const multi = event.ctrlKey || event.metaKey || event.shiftKey;
    const next = new Set(multi ? selected : []);
    const all = segmentIds.every((id) => next.has(id));
    for (const id of segmentIds) {
      if (multi && all) next.delete(id);
      else next.add(id);
    }
    setSelected(next);
    const last = segmentIds.at(-1) ?? null;
    setCurrentSegmentId(last);
    latest.current.onActiveSegment?.([...next].at(-1) ?? null);
  };

  const segments = document?.segments ?? [];
  const speakerList = useMemo(() => document?.speakers ?? [], [document?.speakers]);
  const speakerColors = useMemo(
    () => speakerColorIndex(document?.speakers ?? []),
    [document?.speakers],
  );
  const documentRevision = document?.docRevision;
  // 段落・発話の部品へ渡す操作。中身は描画ごとに最新へ差し替え、関数そのものは変えない
  // （変えると、文書が更新されるたびに全部の発話が描き直しになる）。
  actionHandlers.current = {
    commitText,
    join: (segment, direction, text) => void joinSegment(segment, direction, text),
    noteDirty,
    activate: (segmentId) => {
      setCurrentSegmentId(segmentId);
      latest.current.onActiveSegment?.(segmentId);
      centerActive(segmentId);
    },
    editNote: (segmentId) => latest.current.onEditNote?.(segmentId),
    selectParagraph,
    startNameEdit: setEditingParagraph,
    renameParagraph: (segmentIds, original, name) =>
      onRenameParagraph?.(segmentIds, original, name),
    finishNameEdit,
  };
  const paragraphsRef = useRef<readonly Paragraph[]>([]);
  const paragraphs = useMemo(
    () => reuseParagraphs(paragraphsRef.current, buildParagraphs(segments, names)),
    [segments, names],
  );
  paragraphsRef.current = paragraphs;
  const segmentList = paragraphs.map((paragraph) => (
    <TranscriptParagraph
      key={paragraph.id}
      paragraph={paragraph}
      names={names}
      speakers={speakerList}
      colors={speakerColors}
      showSpeakers={showSpeakers}
      readOnly={readOnly}
      editingName={editingParagraph === paragraph.id}
      selected={selected}
      currentSegmentId={
        currentSegmentId !== null &&
        paragraph.segments.some((segment) => segment.id === currentSegmentId)
          ? currentSegmentId
          : null
      }
      hiddenAutoReplace={hiddenAutoReplace}
      silentGone={silentGone}
      suggestionUi={suggestionUi.current}
      caretGoal={caretGoal}
      crossSelect={crossSelection.select}
      drafts={drafts}
      actions={actions}
    />
  ));

  const applySuggestion = (segmentId: string, suggestionId: string) => {
    if (documentRevision === undefined) return;
    clearAutoReplaceHints();
    setOpenSuggestion(null);
    void latest.current
      .onCommand({
        type: "ApplySuggestion",
        baseDocRevision: documentRevision,
        segmentId,
        suggestionId,
      })
      .then((result) => {
        if (result.status === "rejected" && result.code === "UnknownItem") {
          setSilentGone((current) => new Set(current).add(suggestionId));
        }
      });
  };
  const dismissSuggestion = (segmentId: string, suggestionId: string) => {
    clearAutoReplaceHints();
    setOpenSuggestion(null);
    void latest.current
      .onCommand({
        type: "DismissSuggestion",
        segmentId,
        suggestionId,
      })
      .then((result) => {
        if (result.status === "rejected" && result.code === "UnknownItem") {
          setSilentGone((current) => new Set(current).add(suggestionId));
        }
      });
  };
  const openSegment = openSuggestion
    ? (segments.find((segment) => segment.id === openSuggestion.segmentId) ??
      null)
    : null;
  const openSuggestions =
    openSegment?.suggestions.filter((item) => !silentGone.has(item.id)) ?? [];
  useEffect(() => {
    if (!openSuggestion) return;
    const close = () => setOpenSuggestion(null);
    window.addEventListener("scroll", close, true);
    window.addEventListener("resize", close);
    return () => {
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("resize", close);
    };
  }, [openSuggestion]);

  return (
    <section className={styles.pane} aria-label="文字起こし">
      {(title || headerActions) && (
        <div className={styles.toolbar}>
          <h2 className={styles.title}>{title ?? "文字起こし"}</h2>
          {headerActions}
        </div>
      )}
      <div
        className={[
          styles.body,
          showSpeakers ? "" : styles.noGutter,
        ].join(" ")}
        style={
          { "--line-height": String(lineHeight) } as CSSProperties
        }
        ref={bodyRef}
        data-transcript-body=""
        tabIndex={-1}
        onScroll={() => onUserScrollTranscript?.()}
        onBlur={(event) => {
          const next = event.relatedTarget;
          if (next instanceof Node && event.currentTarget.contains(next)) return;
          setCurrentSegmentId(null);
        }}
        onKeyDownCapture={onStructureKeyDown}
        onMouseDownCapture={crossSelection.onMouseDownCapture}
        onKeyDown={onBodyKeyDown}
        onPaste={onBodyPaste}
        onCut={onBodyCut}
        onCopy={onBodyCopy}
      >
        <textarea
          ref={imeRef}
          className={styles.imeProxy}
          aria-hidden
          tabIndex={-1}
          data-testid="ime-proxy"
          onCompositionEnd={(e) => finishIme(e.currentTarget.value)}
          onInput={(e) => {
            if (!(e.nativeEvent as InputEvent).isComposing) {
              finishIme(e.currentTarget.value);
            }
          }}
          onBlur={() => {
            imeSpanRef.current = null;
          }}
        />
        {banner}
        {segmentList}
        {partial && (
          <div
            className={`${styles.paragraph} ${styles.partial}`}
            aria-live="polite"
          >
            {showSpeakers && (
              <span className={styles.speakerLabel}>
                <span className={styles.speaker}>認識途中</span>
                <span className={styles.speakerSep} aria-hidden>
                  {" : "}
                </span>
              </span>
            )}
            <div className={styles.paragraphText}>
              <PartialText text={partial.text} rate={partialRate} />
              {partial.others.map((text, i) => (
                <PartialText key={i} text={text} rate={partialRate} />
              ))}
            </div>
          </div>
        )}
        {document && document.segments.length === 0 && !partial && (
          <p className={styles.empty}>
            {document.audio
              ? "まだ文字起こししていません。上の「文字起こし」で始めます。"
              : "音声がありません。ホームの「音声から作成」か、上の録音で始めます。"}
          </p>
        )}
      </div>
      {footerStart && <div className={styles.footer}>{footerStart}</div>}

      {openSuggestion &&
        openSegment &&
        openSuggestions.length > 0 &&
        createPortal(
          <div
            className={styles.suggestionPopover}
            role="group"
            aria-label="候補"
            style={{ top: openSuggestion.top, left: openSuggestion.left }}
            onMouseEnter={() => suggestionUi.current.cancelHide()}
            onMouseLeave={() => suggestionUi.current.hide()}
          >
            {openSuggestions.map((suggestion) => (
              <span key={suggestion.id} className={styles.suggestionRow}>
                <button
                  type="button"
                  className={styles.suggestionChoice}
                  disabled={
                    documentRevision === undefined || openSegment.locked
                  }
                  onClick={() =>
                    applySuggestion(openSegment.id, suggestion.id)
                  }
                >
                  <span className={styles.suggestionKind}>
                    {SUGGESTION_KIND[suggestion.kind]}
                  </span>
                  {suggestion.replacement}
                </button>
                <button
                  type="button"
                  className={styles.suggestionDismiss}
                  disabled={!document || openSegment.locked}
                  aria-label={`${SUGGESTION_KIND[suggestion.kind]}を取り下げ`}
                  onClick={() =>
                    dismissSuggestion(openSegment.id, suggestion.id)
                  }
                >
                  取り下げ
                </button>
              </span>
            ))}
          </div>,
          window.document.body,
        )}
    </section>
  );
}

/** Partial の本文（文字送り。確定とは独立した表示の演出）。 */
function PartialText({ text, rate }: { text: string; rate: number }) {
  const shown = useTypewriter(text, rate);
  return (
    <p className={styles.partialText} aria-label={text}>
      {shown}
    </p>
  );
}
