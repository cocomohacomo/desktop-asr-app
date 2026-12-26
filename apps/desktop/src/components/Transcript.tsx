import type {
  BreakSpeakers,
  CommandResult,
  Command,
  DocumentView,
  PartialView,
  SegmentView,
  SuggestionView,
  TextPos,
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
  editablePlainText,
  hostOf,
  hostTexts,
  moveCaret,
  placeCaret,
  placeCaretAt,
  revealCaret,
  segmentHosts,
  type CaretMove,
} from "../app/bodyCaret.ts";
import { changedPoint } from "../app/changedPoint.ts";
import {
  buildParagraphs,
  needsSpaceBetween,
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
  type SegmentPoint,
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

/** 描いてある要素の並びが runs と同じか（打った文字を含めて中身が合っていれば、作り直さない）。 */
function matchesRuns(host: HTMLElement, expected: readonly HTMLElement[]): boolean {
  return (
    host.childNodes.length === expected.length &&
    expected.every((el, i) => host.childNodes[i]!.isEqualNode(el))
  );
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
  const next: HTMLElement[] = [];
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
    next.push(wrap);
  });
  // 確定した直後は、画面の文字がそのまま文書の文字になる。
  if (matchesRuns(host, next)) return;
  // 作り直すときは、中にあった選択・キャレットを同じ文字の位置へ戻す。
  const selection = doc.getSelection();
  const edge = (node: Node | null, offset: number) =>
    node && host.contains(node) ? pointFromDom(node, offset) : null;
  const anchor = edge(selection?.anchorNode ?? null, selection?.anchorOffset ?? 0);
  const focus = edge(selection?.focusNode ?? null, selection?.focusOffset ?? 0);
  const outer = selection && {
    anchor: { node: selection.anchorNode, offset: selection.anchorOffset },
    focus: { node: selection.focusNode, offset: selection.focusOffset },
  };
  host.replaceChildren(...next);
  if (!selection || !outer || (!anchor && !focus)) return;
  const a = anchor ? domPointIn(host, anchor.codeUnit) : outer.anchor;
  const f = focus ? domPointIn(host, focus.codeUnit) : outer.focus;
  if (a.node && f.node) selection.setBaseAndExtent(a.node, a.offset, f.node, f.offset);
}

/** 貼り付け・ドロップの文字を 1 行にする（欧文どうしの改行だけ空白にし、和文は詰める）。 */
function singleLine(text: string): string {
  return text
    .split(/\r?\n/)
    .filter((line) => line !== "")
    .reduce((all, line) => all + (all && needsSpaceBetween(all, line) ? " " : "") + line, "");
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
  const nodes = segmentHosts(root).filter((node) => node.isContentEditable);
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
  const nodes = root ? segmentHosts(root) : [];
  const next = nodes[nodes.indexOf(host) + (forward ? 1 : -1)];
  if (!next) return false;
  const texts = hostTexts(next);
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
 * ブラウザの取り消しの単位を区切る。文書に入れた文字と続きの入力が 1 つの単位のままだと、
 * Ctrl+Z で文書に入れた分までブラウザが戻してしまう。キャレットを動かして戻すと区切れる。
 */
function closeTyping(host: HTMLElement) {
  const selection = host.ownerDocument.getSelection();
  if (host.ownerDocument.activeElement !== host || !selection?.isCollapsed) return;
  const { focusNode, focusOffset } = selection;
  if (!focusNode || !host.contains(focusNode)) return;
  selection.selectAllChildren(host);
  selection.collapse(focusNode, focusOffset);
}

/**
 * 発話本文。クリックでその位置にキャレットを置き、ドラッグで範囲を選ぶ。
 * 入力は、発話を離れたとき・保存や構造の操作の前に自動で文書へ入る。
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
  onBreak,
  onJoin,
  onMove,
  crossSelect,
  drafts,
}: {
  /** 未確定の入力を確定する関数の置き場（発話の id ごと）。 */
  drafts: Map<string, () => Promise<boolean>>;
  crossSelect: CrossSelect;
  /** Enter: キャレットの位置で改段落する。 */
  onBreak: () => void;
  /** 先頭の Backspace・末尾の Delete: 境目の向こうを消す・段落をつなげる。 */
  onJoin: (host: HTMLElement, direction: -1 | 1, word: boolean) => void;
  /** Home/End・Ctrl+矢印・PageUp/Down。 */
  onMove: (move: CaretMove, extend: boolean) => void;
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
  const segmentRef = useRef(segment);
  segmentRef.current = segment;
  /** 送っている途中の確定（重ねて送らない）。 */
  const inflight = useRef<Promise<boolean> | null>(null);
  runsRef.current = runs;
  suggestionsRef.current = suggestions;
  onCommitRef.current = onCommit;
  onDirtyRef.current = onDirty;

  const setDirty = (next: boolean) => {
    if (dirty.current === next) return;
    dirty.current = next;
    onDirtyRef.current(segment.id, next);
  };

  useLayoutEffect(() => {
    const host = ref.current;
    if (!host) return;
    if (pending.current !== null && segment.text !== pending.current) return;
    pending.current = null;
    // 確定を待つ間に続きが打たれていたら、画面の文字を残す。
    if (dirty.current && editablePlainText(host) !== segment.text) return;
    setDirty(false);
    paintTextRuns(host, segment, runs, suggestionsRef.current);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [segment, runs]);

  /** 入力を文書へ入れる。待つ間に続きが打たれていれば、それも入れる。 */
  const sendDraft = async () => {
    for (let round = 0; round < 5; round += 1) {
      const host = ref.current;
      if (!host) return true;
      const next = editablePlainText(host);
      if (next === segmentRef.current.text) {
        setDirty(false);
        return true;
      }
      pending.current = next;
      if (!(await onCommitRef.current(segmentRef.current, next))) {
        pending.current = null;
        return false;
      }
      closeTyping(host);
    }
    return true;
  };
  const commitDraft = () => {
    inflight.current ??= sendDraft().finally(() => {
      inflight.current = null;
    });
    return inflight.current;
  };
  const commitDraftRef = useRef(commitDraft);
  commitDraftRef.current = commitDraft;
  useEffect(() => registerDraft(drafts, segment.id, commitDraftRef), [drafts, segment.id]);
  useEffect(() => {
    const id = segment.id;
    const host = ref.current;
    return () => {
      if (dirty.current && !host?.isConnected) onDirtyRef.current(id, false);
    };
  }, [segment.id]);

  const crossEdge = (step: -1 | 1) => {
    const host = ref.current;
    if (!host) return false;
    const root = host.closest("section");
    const nodes = (root ? segmentHosts(root) : []).filter((node) => node.isContentEditable);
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
        const host = event.currentTarget;
        const changed = editablePlainText(host) !== segment.text;
        // 打った文字だけを取り消して元に戻った状態では、やり直しもブラウザに任せる。
        const type = (event.nativeEvent as InputEvent).inputType;
        if (type === "historyUndo") host.dataset.redoable = "";
        else if (type !== "historyRedo") delete host.dataset.redoable;
        setDirty(changed);
        // 別の発話へ文字をドラッグしたときなど、キャレットの無い発話はすぐ文書へ入れる。
        if (changed && host.ownerDocument.activeElement !== host) {
          window.setTimeout(() => void commitDraftRef.current(), 0);
        }
      }}
      onPaste={(event) => {
        // 発話をまたぐ選択の間は本文側で受ける。
        if (!event.currentTarget.isContentEditable) return;
        event.preventDefault();
        const text = pastedText(event);
        if (text === "") return;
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
        if (action.type === "break") {
          event.preventDefault();
          onBreak();
          return;
        }
        if (action.type === "move") {
          event.preventDefault();
          event.stopPropagation();
          onMove(action.move, action.extend);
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
          onJoin(host, action.direction, action.word);
          return;
        }
        if (action.type === "cross-segment") {
          if (crossEdge(action.step)) event.preventDefault();
        }
      }}
    />
  );
}

/** 段落・発話の部品から呼ぶ本文の操作。 */
interface TranscriptActions {
  commitText: (segment: SegmentView, text: string) => Promise<boolean>;
  breakAtCaret: () => void;
  join: (host: HTMLElement, direction: -1 | 1, word: boolean) => void;
  move: (move: CaretMove, extend: boolean) => void;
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
  /** 名前欄を閉じる。revert は Esc（区切ったばかりの段落なら、区切りごと取り消す）。 */
  finishNameEdit: (firstSegmentId: string | undefined, revert?: boolean) => void;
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
    breakAtCaret: () => latest.current?.breakAtCaret(),
    join: (...args) => latest.current?.join(...args),
    move: (...args) => latest.current?.move(...args),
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
        onBreak={actions.breakAtCaret}
        onJoin={actions.join}
        onMove={actions.move}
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
            onCancel={(escaped) => actions.finishNameEdit(ids[0], escaped)}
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

/** 構造を変える操作の結果: キャレットを置く所。 */
interface OpResult extends SegmentPoint {
  /** 画面の外なら中央へ送る。 */
  center?: boolean;
  /** 区切った段落の名前欄を開く（revision は区切った後の版、back は元のキャレット）。 */
  nameEdit?: { segmentId: string; revision: number; back: SegmentPoint };
}

const REJECTED: CommandResult = { status: "rejected", code: "PendingEdit", message: "" };

/** 話者名の付かない本文だけの写し（このアプリの本文どうしの貼り付けに使う）。 */
const BODY_TEXT_TYPE = "text/x-vdoc-body";

function pastedText(event: ClipboardEvent): string {
  const data = event.clipboardData;
  return singleLine(data.getData(BODY_TEXT_TYPE) || data.getData("text/plain"));
}

/** 選んだ範囲の文字をつなげる（画面と同じく、欧文どうしの境目だけ空白を入れる）。 */
function selectedText(segments: readonly SegmentView[], range: TextSpan): string {
  return singleLine(spanText(segments, range));
}

function commandKey(event: KeyboardEvent): boolean {
  return event.ctrlKey || event.metaKey || event.altKey;
}

export type HistoryDirection = "undo" | "redo";

/** 本文の選択（発話をまたいでもよい）。DOM ではなく発話と文字の位置で持つので、描き直しても戻せる。 */
export interface BodySelection {
  anchor: SegmentPoint;
  focus: SegmentPoint;
}

export interface TranscriptApi {
  /** 元に戻す・やり直し。変わった所へキャレットを移す。 */
  history: (direction: HistoryDirection) => void;
  /** いまの選択と、同じ段落の中で選んでいる文字（段落をまたぐ選択・選択なしなら空）。本文の外なら null。 */
  selection: () => (BodySelection & { text: string }) | null;
  /** 選択を置いて本文にフォーカスを移す。 */
  select: (selection: BodySelection) => void;
}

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
  /** まだ文書に入れていない入力の有無が変わった。 */
  onEditingChange?: (editing: boolean) => void;
  /** 入力をすべて文書に入れる関数を渡す（保存や構造の操作の前に使う）。断られたら false。 */
  commitDraftsRef?: RefObject<(() => Promise<boolean>) | null>;
  /** 本文の選択・履歴の操作を親に渡す。 */
  apiRef?: RefObject<TranscriptApi | null>;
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
  apiRef,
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
  /** 文書の操作の結果を待っている（その間の入力は隠し欄に溜める）。 */
  const holding = useRef(false);
  const dirtyIds = useRef(new Set<string>());
  // 親から毎回新しく渡る関数は ref に置き、メモした本文の一覧からも最新を呼ぶ。
  const latest = useRef({ onCommand, onActiveSegment, onEditNote });
  latest.current = { onCommand, onActiveSegment, onEditNote };
  const docRef = useRef(document);
  docRef.current = document;
  const showSpeakersRef = useRef(showSpeakers);
  showSpeakersRef.current = showSpeakers;
  /** 描き終わった文書を待つ処理。コマンドの結果は文書の更新で届き、発話の要素はその後にできる。 */
  const waiters = useRef(new Set<(doc: DocumentView | null) => void>()).current;
  useLayoutEffect(() => {
    for (const check of [...waiters]) check(document);
  }, [document, waiters]);
  const waitDocument = (ready: (doc: DocumentView) => boolean) =>
    new Promise<DocumentView | null>((resolve) => {
      const finish = () => {
        window.clearTimeout(timer);
        waiters.delete(check);
        resolve(docRef.current);
      };
      const check = (doc: DocumentView | null) => {
        if (doc && ready(doc)) finish();
      };
      const timer = window.setTimeout(finish, 1500);
      waiters.add(check);
      check(shownDocument.current);
    });
  const shownDocument = useRef(document);
  useLayoutEffect(() => {
    shownDocument.current = document;
  });
  /** ids のどれかが変わる（消える・中身が替わる）まで待つ。変わらない発話は同じオブジェクトのまま届く。 */
  const waitChanged = (before: DocumentView, ids: readonly string[]) => {
    const wanted = new Set(ids);
    const old = before.segments.filter((s) => wanted.has(s.id));
    return waitDocument((doc) => {
      const now = new Set(doc.segments);
      return old.some((s) => !now.has(s));
    });
  };
  const onEditingChangeRef = useRef(onEditingChange);
  onEditingChangeRef.current = onEditingChange;
  const drafts = useRef(new Map<string, () => Promise<boolean>>()).current;
  /** 打った文字をすべて文書に入れる。断られたら false。 */
  const flushDrafts = async () => {
    for (const id of [...dirtyIds.current]) {
      const commit = drafts.get(id);
      if (commit && !(await commit())) return false;
    }
    return true;
  };
  useEffect(() => {
    if (!commitDraftsRef) return undefined;
    commitDraftsRef.current = flushDrafts;
    return () => {
      commitDraftsRef.current = null;
    };
  });

  useEffect(() => {
    if (!focusSegmentId) return;
    const el = window.document.getElementById(`segment-${focusSegmentId}`);
    // タイムラインなどから移ったとき: 中央へ送り（端ではいちばん近い位置）、フォーカスする。
    centerSegment(focusSegmentId, bodyRef.current);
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
    // 本文を直している間は、認識の追従で画面を動かさない。
    if (hostOf(window.document.activeElement)) return;
    const el = window.document.getElementById(`segment-${followSegmentId}`);
    el?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [followSegmentId]);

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
    if (holding.current) return;
    const point = lastCaret.current;
    const active = window.document.activeElement;
    if (lost.isConnected || !point) return;
    if (active && active !== window.document.body) return;
    const host = bodyRef.current?.querySelector<HTMLElement>(
      `[${SEGMENT_TEXT_ATTR}="${CSS.escape(point.segmentId)}"]`,
    );
    if (host) placeCaretAt(host, point.codeUnit);
  });

  // 保存中は編集できない。終わったら、元の選択・キャレットで続きを打てるようにする。
  const beforeReadOnly = useRef<ReturnType<typeof selectionPoints>>(null);
  useLayoutEffect(() => {
    const focused = Boolean(
      bodyRef.current?.contains(window.document.activeElement) &&
        (hostOf(window.document.activeElement) || crossSelection.isCross()),
    );
    crossSelection.syncEditable(readOnly);
    if (readOnly) {
      beforeReadOnly.current = focused ? selectionPoints() : null;
      return;
    }
    const points = beforeReadOnly.current;
    beforeReadOnly.current = null;
    const active = window.document.activeElement;
    if (!points || (active && active !== window.document.body && !hostOf(active))) return;
    if (!crossSelection.isCross()) restorePoints(points);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [readOnly]);

  // ブラウザ標準の書式・改行・ドロップのうち、本文に合わないものを止める。
  useEffect(() => {
    const body = bodyRef.current;
    if (!body) return undefined;
    const onBeforeInput = (event: InputEvent) => {
      const host = hostOf(event.target as Node);
      if (!host) return;
      const type = event.inputType;
      if (type.startsWith("format") || type === "insertParagraph" || type === "insertLineBreak") {
        event.preventDefault();
        return;
      }
      if (type !== "insertFromDrop") return;
      event.preventDefault();
      const text = singleLine(event.dataTransfer?.getData("text/plain") ?? "");
      const target = event.getTargetRanges()[0];
      if (target) {
        host.focus({ preventScroll: true });
        window.getSelection()?.collapse(target.startContainer, target.startOffset);
      }
      if (text) host.ownerDocument.execCommand("insertText", false, text);
    };
    body.addEventListener("beforeinput", onBeforeInput);
    return () => body.removeEventListener("beforeinput", onBeforeInput);
  }, []);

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
  };

  const commitText = async (shown: SegmentView, text: string) => {
    const doc = docRef.current;
    const segment = doc?.segments.find((s) => s.id === shown.id);
    if (!doc || !segment) return true;
    // 全文置換は文字ごとの時刻・話者を失うので、いまの本文との差分だけを送る。
    const ops = minimalSegmentOps(segment.id, segment.text, text);
    if (ops.length === 0) return true;
    const result = await latest.current.onCommand({
      type: "CommitSegmentEdit",
      baseDocRevision: doc.docRevision,
      ops,
    });
    if (result.status === "rejected") return false;
    clearAutoReplaceHints();
    await waitChanged(doc, [segment.id]);
    return true;
  };

  /** いまの選択の両端（発話と UTF-16 位置）。本文の外なら null。 */
  const selectionPoints = () => {
    const selection = window.getSelection();
    if (!selection?.anchorNode || !selection.focusNode) return null;
    const anchor = pointFromDom(selection.anchorNode, selection.anchorOffset);
    const focus = pointFromDom(selection.focusNode, selection.focusOffset);
    return anchor && focus ? { anchor, focus } : null;
  };

  /**
   * 表示中の本文で、Segment をまたいだ選択への削除・入力・貼り付け・切り取り（UX-04）。
   * 1 つの TextOp にまとめて送るので、Undo は 1 単位。隣の Segment は自動で結合しない。
   */
  const currentSelectionSpan = () => {
    const points = selectionPoints();
    return document && points
      ? selectionSpan(document.segments, points.anchor, points.focus)
      : null;
  };

  const textHost = (segmentId: string) =>
    bodyRef.current?.querySelector<HTMLElement>(
      `[${SEGMENT_TEXT_ATTR}="${CSS.escape(segmentId)}"]`,
    ) ?? null;

  /** 選択（発話をまたいでもよい）を戻し、本文にフォーカスを置く。発話が無くなっていれば本文だけ。 */
  const restorePoints = (points: BodySelection) => {
    const anchorHost = textHost(points.anchor.segmentId);
    const focusHost = textHost(points.focus.segmentId);
    if (!focusHost) {
      bodyRef.current?.focus({ preventScroll: true });
      return;
    }
    if (!anchorHost) {
      placeCaretAt(focusHost, points.focus.codeUnit);
      return;
    }
    if (anchorHost === focusHost) focusHost.focus({ preventScroll: true });
    crossSelection.select(
      domPointIn(anchorHost, points.anchor.codeUnit),
      domPointIn(focusHost, points.focus.codeUnit),
    );
  };

  const inSegmentText = (target: EventTarget | null) =>
    target instanceof HTMLElement &&
    Boolean(target.closest(`[${SEGMENT_TEXT_ATTR}]`));

  /** 隠し欄で変換している間は true。終わったら compositionDone を呼ぶ。 */
  const proxyComposing = useRef(false);
  const compositionDone = useRef<(() => void) | null>(null);

  /**
   * 文書の構造を変える操作を行い、終わったらキャレットを置く。
   * 待つ間に打たれた文字（変換も）は隠し欄に溜め、キャレットの所へ入れる。
   * op がキャレットを返さなければ（何も変わらない・断られた）、元の選択に戻す。
   */
  const withCaret = async (op: () => Promise<OpResult | null>, typed = "") => {
    const proxy = imeRef.current;
    if (holding.current || !proxy) return;
    const saved = selectionPoints();
    holding.current = true;
    crossSelection.exit();
    proxy.value = typed;
    proxy.focus({ preventScroll: true });
    let result: OpResult | null = null;
    try {
      result = await op();
      if (proxyComposing.current) {
        await new Promise<void>((resolve) => {
          compositionDone.current = resolve;
        });
      }
    } finally {
      holding.current = false;
    }
    const text = proxy.value;
    proxy.value = "";
    // 待つ間にほかの所へ移っていたら、キャレットを奪わない。
    if (window.document.activeElement !== proxy && text === "") return;
    if (result?.nameEdit && text === "") {
      openNameEditorFor(result.nameEdit, result);
      return;
    }
    const host = result && textHost(result.segmentId);
    if (result && host) placeCaretAt(host, result.codeUnit);
    else if (saved) restorePoints(saved);
    else bodyRef.current?.focus({ preventScroll: true });
    if (bodyRef.current) revealCaret(bodyRef.current, result?.center);
    if (text === "") return;
    const [line = "", ...rest] = text.split("\n");
    if (line) window.document.execCommand("insertText", false, line);
    if (rest.length > 0) breakAtCaret(rest.join("\n"));
  };

  /** 発話の書記素位置を、いまの本文の UTF-16 位置にする。 */
  const codeUnitAt = (text: string, offset: number) =>
    graphemes(text).slice(0, offset).join("").length;

  /** 選択を text に置き換える（空なら消す）。span は変換を始めたときの範囲と版。 */
  const editSelection = (
    text: string,
    started?: { span: TextSpan; revision: number } | null,
    then?: () => void,
  ) => {
    if (!document || readOnly) return;
    const points = started ? null : selectionPoints();
    if (!started && !points) return;
    const line = singleLine(text);
    void withCaret(async () => {
      if (!(await flushDrafts())) return null;
      const doc = docRef.current;
      const range =
        started?.span ??
        (doc && points ? selectionSpan(doc.segments, points.anchor, points.focus) : null);
      if (!doc || !range) return null;
      const ids = segmentsInSpan(doc.segments, range);
      const inside = new Set(ids);
      if (doc.segments.some((s) => inside.has(s.id) && s.locked)) return null;
      const first = doc.segments.find((s) => s.id === range.start.segmentId);
      const at = codeUnitAt(first?.text ?? "", range.start.offset);
      const start = doc.segments.findIndex((s) => s.id === range.start.segmentId);
      const next = doc.segments[start + ids.length]?.id;
      const previous = doc.segments[start - 1];
      clearAutoReplaceHints();
      const result = await latest.current.onCommand({
        type: "CommitSegmentEdit",
        // 範囲を取った時点の版（IME の変換中に届いた更新の上に、ずれた位置で書かない, S3-002）。
        // コアはこの版に対して編集し、最新の文書へ重ねる（重ならなければ拒否する）。
        baseDocRevision: started?.revision ?? doc.docRevision,
        ops: [spanEditOp(range, line)],
      });
      if (result.status === "rejected") return null;
      const after = await waitChanged(doc, ids);
      const has = (id: string | undefined) =>
        id !== undefined && Boolean(after?.segments.some((s) => s.id === id));
      if (has(range.start.segmentId)) {
        return { segmentId: range.start.segmentId, codeUnit: at + line.length };
      }
      // 先頭の発話ごと消えたら、続きの先頭（無ければ前の終わり）へ。
      if (has(range.end.segmentId)) {
        return { segmentId: range.end.segmentId, codeUnit: line.length };
      }
      if (has(next)) return { segmentId: next!, codeUnit: 0 };
      return previous ? { segmentId: previous.id, codeUnit: previous.text.length } : null;
    }).then(then);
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
    if (started && text !== "") void editSelection(text, started);
    bodyRef.current?.focus({ preventScroll: true });
  };

  /** キャレットのある発話と位置（入力は文書に入れてから数える）。発話が消えたら隣の端。 */
  const caretInDocument = async (point: SegmentPoint) => {
    const before = docRef.current;
    if (!before || !(await flushDrafts())) return null;
    const doc = docRef.current;
    const index = doc?.segments.findIndex((s) => s.id === point.segmentId) ?? -1;
    if (doc && index >= 0) {
      const segment = doc.segments[index]!;
      const offset = graphemeOffsetFromCodeUnit(segment.text, point.codeUnit);
      if (segment.locked || offset === null) return null;
      return { doc, index, segment, offset, length: graphemeLength(segment.text) };
    }
    return null;
  };

  const paragraphOf = (doc: DocumentView, segmentId: string) => {
    const all = buildParagraphs(doc.segments, names);
    const index = all.findIndex((p) => p.segments.some((s) => s.id === segmentId));
    return { all, index, paragraph: all[index] };
  };

  /** 分けた後ろ側の発話（ID は新しくなる）。 */
  const rightOf = (before: DocumentView, after: DocumentView | null, text: string, index: number) => {
    const known = new Set(before.segments.map((s) => s.id));
    return (
      after?.segments.find((s) => !known.has(s.id) && s.text === text) ??
      after?.segments[index + 1]
    );
  };

  /** Enter: 話者はそのままで改段落する。範囲があれば消してから。 */
  const breakAtCaret = (typed = "") => {
    if (readOnly || holding.current) return;
    if (crossSelection.isCross()) {
      editSelection("", null, () => breakAtCaret(typed));
      return;
    }
    if (window.getSelection()?.isCollapsed === false) {
      window.document.execCommand("delete");
    }
    const point = selectionPoints()?.focus;
    if (!point) return;
    void withCaret(async () => {
      const at = await caretInDocument(point);
      if (!at) return null;
      const { doc, segment, offset, length } = at;
      const stay = { segmentId: segment.id, codeUnit: point.codeUnit };
      const { all, index, paragraph } = paragraphOf(doc, segment.id);
      const place = paragraph?.segments.findIndex((s) => s.id === segment.id) ?? 0;
      if (offset > 0 && offset < length) {
        const result = await latest.current.onCommand({
          type: "BreakParagraph",
          baseDocRevision: doc.docRevision,
          at: { segmentId: segment.id, offset },
        });
        if (result.status === "rejected") return null;
        const after = await waitChanged(doc, [segment.id]);
        const right = rightOf(doc, after, segment.text.slice(point.codeUnit), at.index);
        return right ? { segmentId: right.id, codeUnit: 0 } : null;
      }
      // 発話の境目なら、後ろの発話から新しい段落。段落の終わりなら次の段落へ移るだけ。
      const next = offset === 0 ? segment : paragraph?.segments[place + 1];
      if (!next) {
        const following = all[index + 1]?.segments[0];
        return following ? { segmentId: following.id, codeUnit: 0 } : stay;
      }
      if (next === paragraph?.segments[0] || next.locked) return stay;
      const result = await latest.current.onCommand({
        type: "BreakParagraph",
        baseDocRevision: doc.docRevision,
        at: { segmentId: next.id, offset: 0 },
      });
      if (result.status === "rejected") return null;
      await waitChanged(doc, [next.id]);
      return { segmentId: next.id, codeUnit: 0 };
    }, typed);
  };

  /** Shift+Enter: 改段落して、後ろを別の話者（見当）にする。名前欄を開いてすぐ直せるようにする。 */
  const splitAtCaret = () => {
    if (readOnly || holding.current) return;
    const point = selectionPoints()?.focus;
    if (!point) return;
    void withCaret(async () => {
      const at = await caretInDocument(point);
      if (!at) return null;
      const { doc, index, segment, offset, length } = at;
      const speakerIds = doc.speakers.map((speaker) => speaker.id);
      const send = (position: TextPos, speakers: BreakSpeakers | undefined) =>
        latest.current.onCommand({
          type: "BreakParagraph",
          baseDocRevision: doc.docRevision,
          at: position,
          ...(speakers ? { speakers } : {}),
        });
      const done = (target: SegmentView | undefined, guessed: boolean, revision: number) =>
        target
          ? {
              segmentId: target.id,
              codeUnit: 0,
              ...(guessed ? { nameEdit: { segmentId: target.id, revision, back: point } } : {}),
            }
          : null;
      if (offset > 0 && offset < length) {
        // 複数話者の発話は、左右それぞれの話者に分ける。
        const plan = planSplitSpeakers(doc.segments, index, offset, length, speakerIds);
        const result = await send(
          { segmentId: segment.id, offset },
          plan
            ? {
                before: plan.left,
                after: plan.right,
                // 同じ話者の段落を区切ったら、段落の残りも新しい段落へ移す。
                following: plan.guessed ? paragraphTail(doc.segments, index) : [],
              }
            : undefined,
        );
        if (result.status === "rejected") return null;
        const after = await waitChanged(doc, [segment.id]);
        const right = rightOf(doc, after, segment.text.slice(point.codeUnit), index);
        return done(right, Boolean(plan?.guessed), after?.docRevision ?? 0);
      }
      // 先頭・末尾では発話は分けず、その境目で段落を区切る（末尾なら次の発話から新しい段落）。
      const target = doc.segments[offset === 0 ? index : index + 1];
      const before = doc.segments[offset === 0 ? index - 1 : index];
      if (!target || !before || segmentSpeakerKey(before) !== segmentSpeakerKey(target)) return null;
      const plan = planParagraphBreak(doc.segments, doc.segments.indexOf(target), speakerIds);
      const result = await send(
        { segmentId: target.id, offset: 0 },
        plan
          ? { before: null, after: plan.speaker, following: plan.targets.slice(1) }
          : undefined,
      );
      if (result.status === "rejected") return null;
      const after = await waitChanged(doc, [target.id]);
      return done(target, plan !== null, after?.docRevision ?? 0);
    });
  };

  /** Shift+Enter で区切ったばかりの段落。名前欄の Esc で区切りごと取り消す。 */
  const justBroken = useRef<{ paragraphId: string; revision: number; back: SegmentPoint } | null>(
    null,
  );

  /** 見当で決めた話者は、名前欄を開いてすぐ直せるようにする（Enter でそのまま、打てば変更）。 */
  const openNameEditorFor = (edit: NonNullable<OpResult["nameEdit"]>, caret: SegmentPoint) => {
    const paragraphId = textHost(edit.segmentId)?.closest<HTMLElement>("[data-paragraph]")
      ?.dataset.paragraph;
    if (showSpeakersRef.current && paragraphId) {
      justBroken.current = { paragraphId, revision: edit.revision, back: edit.back };
      setEditingParagraph(paragraphId);
      return;
    }
    const host = textHost(caret.segmentId);
    if (host) placeCaretAt(host, caret.codeUnit);
  };

  /** 元に戻す・やり直し。打っている途中の文字を先に文書へ入れ、変わった所へキャレットを移す。 */
  const runHistory = (direction: HistoryDirection, back?: SegmentPoint) => {
    const caret = selectionPoints()?.focus;
    // 文書の履歴へ移ったら、やり直しもブラウザではなく文書に任せる。
    for (const el of bodyRef.current?.querySelectorAll<HTMLElement>("[data-redoable]") ?? []) {
      delete el.dataset.redoable;
    }
    void withCaret(async () => {
      if (!(await flushDrafts())) return null;
      const before = docRef.current;
      const result = await latest.current.onCommand({
        type: direction === "undo" ? "Undo" : "Redo",
      });
      if (!before || result.status === "rejected") return null;
      const after = await waitDocument((doc) => doc.docRevision !== before.docRevision);
      if (back) return back;
      const point = after && changedPoint(before.segments, after.segments);
      // 話者や印だけが変わったときは、その発話の中のキャレットを動かさない。
      if (!point || (!point.textChanged && point.segmentId === caret?.segmentId)) return null;
      return { ...point, center: true };
    });
  };
  useEffect(() => {
    if (!apiRef) return undefined;
    apiRef.current = {
      history: (direction) => runHistory(direction),
      selection: () => {
        const points = selectionPoints();
        if (!points) return null;
        const paragraphs = new Set(
          [points.anchor, points.focus].map((p) =>
            textHost(p.segmentId)?.closest("[data-paragraph]"),
          ),
        );
        if (paragraphs.size > 1) return { ...points, text: "" };
        const root = window.document.createElement("div");
        root.append(window.getSelection()!.getRangeAt(0).cloneContents());
        return { ...points, text: singleLine(hostTexts(root).map((n) => n.data).join("")) };
      },
      select: (selection) => {
        crossSelection.exit();
        restorePoints(selection);
        if (bodyRef.current) revealCaret(bodyRef.current, true);
      },
    };
    return () => {
      apiRef.current = null;
    };
  });

  /** 発話が掛かるチャンク（2 つ以上なら発話の結合に続けてチャンクも結合する）。 */
  const chunkIdsOf = (doc: DocumentView, chosen: readonly SegmentView[]) =>
    doc.chunks
      .filter((chunk) => chosen.some((segment) => segment.chunkIds.includes(chunk.id)))
      .sort((a, b) => a.start - b.start)
      .map((chunk) => chunk.id);

  /** 発話を 1 つに結合し、`at` 番目の発話の終わりだった所へキャレットを置く。 */
  const mergeSegments = async (doc: DocumentView, chosen: readonly SegmentView[]) => {
    const first = chosen[0];
    if (!first) return null;
    const ids = chosen.map((s) => s.id);
    const index = doc.segments.indexOf(first);
    const chunkIds = chunkIdsOf(doc, chosen);
    const merged = await latest.current.onCommand({
      type: "MergeSegments",
      baseDocRevision: doc.docRevision,
      segmentIds: ids,
    });
    if (merged.status === "rejected") return null;
    const after = await waitChanged(doc, ids);
    const target = after?.segments[index];
    if (after && chunkIds.length >= 2) {
      await latest.current.onCommand({
        type: "MergeChunks",
        baseDocRevision: after.docRevision,
        chunkIds,
      });
    }
    return target ? { segmentId: target.id, codeUnit: first.text.length } : null;
  };

  /**
   * 発話の先頭の Backspace（-1）・末尾の Delete（1）。
   * 同じ段落の中なら境目の向こうの文字を消す（1 行に続いて見える文なので）。
   * 段落の境目なら、後ろの段落を前の段落へつなげる（話者は前側。元に戻すで戻せる）。
   */
  const joinAt = (host: HTMLElement, direction: -1 | 1, word: boolean) => {
    if (readOnly || holding.current) return;
    const paragraphEl = host.closest("[data-paragraph]");
    const near = paragraphEl ? segmentHosts(paragraphEl) : [];
    const step = direction < 0 ? "backward" : "forward";
    for (let i = near.indexOf(host) + direction; near[i]; i += direction) {
      const sibling = near[i]!;
      if (!sibling.isContentEditable) return;
      if (editablePlainText(sibling) === "") continue;
      placeCaret(sibling, direction < 0 ? "end" : "start");
      if (word) window.getSelection()?.modify("extend", step, "word");
      window.document.execCommand(direction < 0 || word ? "delete" : "forwardDelete");
      return;
    }
    const point = selectionPoints()?.focus;
    const segmentId = host.getAttribute(SEGMENT_TEXT_ATTR);
    if (!point || !segmentId) return;
    const empty = editablePlainText(host) === "" && near.length === 1;
    const hosts = bodyRef.current ? segmentHosts(bodyRef.current) : [];
    const neighbor = hosts[hosts.indexOf(host) + direction]?.getAttribute(SEGMENT_TEXT_ATTR);
    if (!neighbor) return;
    void withCaret(async () => {
      if (!(await flushDrafts())) return null;
      const doc = docRef.current;
      if (!doc) return null;
      // 段落の文字をすべて消した後なら、空の段落が無くなって隣へ移るだけ。
      if (empty || !doc.segments.some((s) => s.id === segmentId)) {
        const other = doc.segments.find((s) => s.id === neighbor);
        return other
          ? { segmentId: other.id, codeUnit: direction < 0 ? other.text.length : 0 }
          : null;
      }
      const { all, index } = paragraphOf(doc, segmentId);
      const front = all[direction < 0 ? index - 1 : index];
      const back = all[direction < 0 ? index : index + 1];
      const last = front?.segments.at(-1);
      const first = back?.segments[0];
      if (!front || !back || !last || !first) return null;
      if (front.speakerId === "mixed") return mergeSegments(doc, [last, first]);
      // 見出しで分かれている同じ話者の段落は、見出しを消すまでつながらない。
      if (front.speakerId === back.speakerId && !first.paragraph) return null;
      const result = await latest.current.onCommand({
        type: "JoinParagraph",
        baseDocRevision: doc.docRevision,
        segmentIds: back.segments.map((s) => s.id),
        speakerId: front.speakerId,
      });
      if (result.status === "rejected") return null;
      await waitChanged(doc, back.segments.map((s) => s.id));
      return direction < 0
        ? { segmentId: first.id, codeUnit: 0 }
        : { segmentId: last.id, codeUnit: last.text.length };
    });
  };

  /** 範囲を選んで Shift+Enter: 選んだ発話を 1 つに結合する。 */
  const mergeSelection = () => {
    if (readOnly) return;
    const points = selectionPoints();
    if (!points) return;
    void withCaret(async () => {
      if (!(await flushDrafts())) return null;
      const doc = docRef.current;
      const span = doc && selectionSpan(doc.segments, points.anchor, points.focus);
      if (!doc || !span) return null;
      const ids = new Set(segmentsInSpan(doc.segments, span));
      if (ids.size < 2) return null;
      return mergeSegments(doc, doc.segments.filter((s) => ids.has(s.id)));
    });
  };

  /** 段落・文書を 1 つの文章としてキャレットを動かす。 */
  const moveInBody = (move: CaretMove, extend: boolean) => {
    const body = bodyRef.current;
    const selection = window.getSelection();
    if (!body || !selection?.anchorNode) return;
    const anchor = { node: selection.anchorNode, offset: selection.anchorOffset };
    moveCaret(body, move, caretGoal);
    if (extend && selection.focusNode) {
      crossSelection.select(anchor, {
        node: selection.focusNode,
        offset: selection.focusOffset,
      });
    }
  };

  const onStructureKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    // 操作の結果を待つ間の隠し欄・名前欄のキーは、本文の操作にしない。
    if (isFormField(event.target)) return;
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
    if (crossSelection.moveOnKey(event)) return;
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
      // 打っている途中の発話を含むときは、確定してから今の位置で範囲を取り直す。
      imeSpanRef.current = { span, revision: document.docRevision };
      proxy.focus({ preventScroll: true });
      return;
    }
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Enter" && !commandKey(event) && crossSelection.isCross()) {
      event.preventDefault();
      breakAtCaret();
      return;
    }
    const printable =
      event.key.length === 1 &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.altKey;
    // Shift+Delete は切り取り（ブラウザが cut を送る）。
    const erase = event.key === "Backspace" || (event.key === "Delete" && !event.shiftKey);
    if (!erase && !printable) return;
    if (!currentSelectionSpan()) return;
    event.preventDefault();
    editSelection(printable ? event.key : "");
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
    const texts = segmentHosts(body).flatMap(hostTexts);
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

  /** トリプルクリック: 段落（同じ話者が続く範囲）を選ぶ。 */
  const onBodyMouseUp = (event: MouseEvent) => {
    if (event.button !== 0 || event.detail !== 3) return;
    const paragraph = hostOf(event.target as Node)?.closest("[data-paragraph]");
    const texts = paragraph ? segmentHosts(paragraph).flatMap(hostTexts) : [];
    const first = texts[0];
    const last = texts.at(-1);
    if (first && last) {
      crossSelection.select({ node: first, offset: 0 }, { node: last, offset: last.length });
    }
  };

  const onBodyPaste = (event: ClipboardEvent<HTMLDivElement>) => {
    if (readOnly || !crossSelection.isCross()) return;
    event.preventDefault();
    editSelection(pastedText(event));
  };

  /**
   * 発話をまたぐ選択の文字。同じ段落の中なら選んだ文字だけ、
   * 段落をまたぐなら話者ごとの段落にする（「話者: 本文」）。
   */
  const writeSelection = (event: ClipboardEvent<HTMLDivElement>): boolean => {
    const range = currentSelectionSpan();
    if (!range || !document || range.start.segmentId === range.end.segmentId) return false;
    event.preventDefault();
    const { paragraph } = paragraphOf(document, range.start.segmentId);
    const plain = selectedText(document.segments, range);
    const same = paragraph?.segments.some((s) => s.id === range.end.segmentId);
    const rate = document.audio?.sampleRate ?? 16_000;
    event.clipboardData.setData(
      "text/plain",
      same ? plain : toSpeakerText(speakerBlocks(document.segments, names, range), rate),
    );
    // このアプリの本文へ貼るときは、話者名を本文に混ぜない。
    event.clipboardData.setData(BODY_TEXT_TYPE, plain);
    return true;
  };
  const onBodyCopy = (event: ClipboardEvent<HTMLDivElement>) => {
    writeSelection(event);
  };
  const onBodyCut = (event: ClipboardEvent<HTMLDivElement>) => {
    if (!crossSelection.isCross() || readOnly) return;
    if (writeSelection(event)) editSelection("");
  };

  /** 段落頭の話者名を押して、その段落の発話を選ぶ。Ctrl・Shift で追加・解除。 */
  useEffect(() => {
    if (!nameEditRequest || readOnly) return;
    const el = window.document.getElementById(`segment-${nameEditRequest.segmentId}`);
    const paragraphId = el?.closest<HTMLElement>("[data-paragraph]")?.dataset.paragraph;
    if (paragraphId) setEditingParagraph(paragraphId);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [nameEditRequest]);

  /** 名前欄を閉じて、その段落の元のキャレット（無ければ段落の先頭）へ戻す。 */
  const finishNameEdit = (firstSegmentId: string | undefined, revert = false) => {
    const broken = justBroken.current;
    justBroken.current = null;
    setEditingParagraph(null);
    setSelected(new Set());
    if (
      revert &&
      broken?.paragraphId === editingParagraph &&
      broken?.revision === docRef.current?.docRevision
    ) {
      runHistory("undo", broken?.back);
      return;
    }
    if (!firstSegmentId) return;
    const caret = lastCaret.current;
    requestAnimationFrame(() => {
      if (window.document.activeElement !== window.document.body) return;
      const first = textHost(firstSegmentId);
      const back = caret && textHost(caret.segmentId);
      if (back && back.closest("[data-paragraph]") === first?.closest("[data-paragraph]")) {
        placeCaretAt(back, caret.codeUnit);
      } else if (first) placeCaret(first, "start");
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
    breakAtCaret: () => breakAtCaret(),
    join: joinAt,
    move: moveInBody,
    noteDirty,
    activate: (segmentId) => {
      setCurrentSegmentId(segmentId);
      latest.current.onActiveSegment?.(segmentId);
    },
    editNote: (segmentId) => latest.current.onEditNote?.(segmentId),
    selectParagraph,
    startNameEdit: setEditingParagraph,
    renameParagraph: (segmentIds, original, name) => {
      // 区切ったばかりの段落の名前は見当なので、「その話者の名前を変える」ではなく段落への割り当てにする。
      const guessed = justBroken.current !== null;
      if (guessed && original !== "mixed" && names.get(original ?? "") === name.trim()) return;
      onRenameParagraph?.(segmentIds, guessed ? "mixed" : original, name);
    },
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
    void flushDrafts()
      .then((ok) =>
        ok
          ? latest.current.onCommand({
              type: "ApplySuggestion",
              baseDocRevision: docRef.current?.docRevision ?? documentRevision,
              segmentId,
              suggestionId,
            })
          : REJECTED,
      )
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
          // 発話を離れたら、打った文字を文書に入れる（ほかの発話・検索欄・別のウィンドウへ移ったとき）。
          const id = hostOf(event.target)?.getAttribute(SEGMENT_TEXT_ATTR);
          if (id && dirtyIds.current.has(id)) void drafts.get(id)?.();
          const next = event.relatedTarget;
          if (next instanceof Node && event.currentTarget.contains(next)) return;
          setCurrentSegmentId(null);
        }}
        onKeyDownCapture={onStructureKeyDown}
        onMouseUp={onBodyMouseUp}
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
          onCompositionStart={() => {
            proxyComposing.current = true;
          }}
          onCompositionEnd={(e) => {
            proxyComposing.current = false;
            compositionDone.current?.();
            compositionDone.current = null;
            if (!holding.current) finishIme(e.currentTarget.value);
          }}
          onInput={(e) => {
            if (!holding.current && !(e.nativeEvent as InputEvent).isComposing) {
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
