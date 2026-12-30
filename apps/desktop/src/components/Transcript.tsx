import type {
  Command,
  CommandResult,
  DocumentView,
  PartialView,
  TextPos,
} from "@desktop-asr/contract";
import {
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type MouseEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { hostOf, hostTexts, placeCaret, revealCaret, textPointNear } from "../app/bodyCaret.ts";
import { bodyClipboard, pasteInto } from "../app/bodyClipboard.ts";
import {
  bodyEditing,
  type SelectionRecognition,
  type BodyEditContext,
  type HistoryDirection,
} from "../app/bodyEditing.ts";
import { bodyKeys, isFormField } from "../app/bodyKeys.ts";
import { ShortcutBindingsContext } from "../app/shortcutHints.tsx";
import { singleLine } from "../app/bodyText.ts";
import { centerSegment } from "../app/centerSegment.ts";
import {
  BREAK_ATTR,
  SEGMENT_TEXT_ATTR,
  selectionPoints,
  type BodySelection,
} from "../app/documentSelection.ts";
import { DEFAULT_LINE_HEIGHT } from "../app/lineHeight.ts";
import { paragraphJoin } from "../app/paragraphJoin.ts";
import {
  buildParagraphs,
  paragraphBlocks,
  reuseParagraphs,
  type Paragraph,
} from "../app/paragraphs.ts";
import { speakerColorIndex } from "../app/timelineView.ts";
import { DEFAULT_PARTIAL_RATE } from "../app/typewriter.ts";
import { rememberCaret, type UndoCaret } from "../app/undoCarets.ts";
import { useBodySelection } from "../app/useBodySelection.ts";
import { useCaretOperation } from "../app/useCaretOperation.ts";
import { useCrossSelection } from "../app/useCrossSelection.ts";
import { useDocumentUpdates } from "../app/useDocumentUpdates.ts";
import { useDrafts } from "../app/useDrafts.ts";
import { useCaretKeeper } from "../app/useCaretKeeper.ts";
import { useInputGuard } from "../app/useInputGuard.ts";
import { useNameEditing } from "../app/useNameEditing.ts";
import { useFollowTail } from "../app/useFollowTail.ts";
import { useRowHeights } from "../app/useRowHeights.ts";
import { useTextReveal, type ShownPartials } from "../app/useTextReveal.ts";
import { useTypewriter } from "../app/useTypewriter.ts";
import type { CaretGoal } from "../app/verticalCaret.ts";
import { BREAK_SPEAKER_ATTR } from "./paintTextRuns.ts";
import { SuggestionPopover, useSuggestionPopover } from "./SuggestionPopover.tsx";
import {
  ParagraphBlock,
  stableActions,
  type TranscriptActions,
} from "./TranscriptParagraph.tsx";
import styles from "./Transcript.module.css";
import { tr } from "../i18n.ts";

const REJECTED: CommandResult = { status: "rejected", code: "PendingEdit", message: "" };

export interface TranscriptApi {
  /** 元に戻す・やり直し。変わった所へキャレットを移す。 */
  history: (direction: HistoryDirection) => void;
  /** いまの選択と、同じ段落の中で選んでいる文字（段落をまたぐ選択・選択なしなら空）。本文の外なら null。 */
  selection: () => (BodySelection & { text: string }) | null;
  /** 本文で最後に選んでいた所（フォーカスがほかへ移っていてもよい）。 */
  lastSelection: () => BodySelection | null;
  /** 選択を置いて本文にフォーカスを移す。 */
  select: (selection: BodySelection, reveal?: boolean) => void;
  /** 選択・キャレットだけを戻す（画面は動かさない）。 */
  restore: (selection: BodySelection) => void;
  /** キャレット（範囲選択ならその始まり）の文書での位置。本文に無ければ null。 */
  caretPosition: () => Promise<TextPos | null>;
  /** いまの選択を覚え、次の操作を元に戻したときにそこへ戻す。断られたら `forget`。 */
  rememberForUndo: () => { forget: () => void };
  /** 選んだ範囲を認識し直す。文字を選んでいなければ false。 */
  reRecognizeSelection: (mode: SelectionRecognition) => boolean;
  /** コマンドメニューの編集（いまの選択・キャレットに対して）。 */
  breakParagraph: () => void;
  splitSpeaker: () => void;
  selectAll: () => void;
  paste: (text: string) => void;
}

export interface TranscriptProps {
  document: DocumentView | null;
  partial: PartialView | null;
  /** 文字送りの速さ（文字/秒、0 は送らない, UX-15）。途中の文字と、認識が確定した本文に使う。 */
  partialRate?: number;
  /** 認識が進んでいる（録音・文字起こし中）。足された発話を文字送りで出す。 */
  recognizing?: boolean;
  /** 途中の文字を出さずに録音している（`preparing` は音声認識の準備中）。本文の終わりにそのことを出す。 */
  listening?: "preparing" | "ready" | null;
  /** 本文の行間（倍率）。段落のあいだも合わせて広がる。⚙ › 表示。 */
  lineHeight?: number;
  readOnly?: boolean;
  focusSegmentId?: string | null;
  /** FinalCommitted 追従。利用者がスクロールしたら親が clear する。 */
  followSegmentId?: string | null;
  onUserScrollTranscript?: () => void;
  /** 本文の右クリック（押した所へキャレットを移した後）。 */
  onBodyMenu?: (at: { x: number; y: number }) => void;
  onActiveSegment?: (segmentId: string | null) => void;
  /** 見出し・メモを直す（見出し・※ を押したとき）。 */
  onEditNote?: (segmentId: string) => void;
  onCommand: (command: Command) => Promise<CommandResult>;
  /** 本文の上に出す案内（保存中・保存の結果）。 */
  banner?: ReactNode;
  /** 本文がまだ無いときに出すもの。 */
  empty?: ReactNode;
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
  /** その発話の段落の名前欄を開く。nonce が変わるたびに開く。 */
  nameEditRequest?: { segmentId: string; nonce: number } | null;
  /** 段落頭に話者を出す（Ctrl+Space のメニューで切り替える）。 */
  showSpeakers?: boolean;
}

const NO_SELECTION: ReadonlySet<string> = new Set();

/**
 * Editor / Transcript（APP-04 編集・分割・結合・話者・提案）。
 * 本文の操作は役割ごとに分けてある: 確定（useDrafts）、選択とキャレット（useBodySelection・
 * useCaretOperation）、改段落と履歴（bodyEditing）、結合（paragraphJoin）、キー（bodyKeys）、
 * 貼り付け（bodyClipboard）。ここではそれらをつなぎ、段落を並べる。
 */
export function Transcript({
  document,
  partial,
  partialRate = DEFAULT_PARTIAL_RATE,
  recognizing = false,
  listening = null,
  lineHeight = DEFAULT_LINE_HEIGHT,
  readOnly = false,
  focusSegmentId = null,
  followSegmentId = null,
  onUserScrollTranscript,
  onBodyMenu,
  onEditNote,
  onActiveSegment,
  onCommand,
  banner,
  empty,
  onEditingChange,
  commitDraftsRef,
  apiRef,
  selectedSegments: selected = NO_SELECTION,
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
  const clearAutoReplaceHints = () => setHiddenAutoReplace(new Set());
  const setSelected = (next: Set<string>) => onSelectedSegmentsChange?.(next);
  const actionHandlers = useRef<TranscriptActions | null>(null);
  const [actions] = useState(() => stableActions(actionHandlers));
  const [currentSegmentId, setCurrentSegmentId] = useState<string | null>(
    null,
  );
  const caretGoal = useRef<CaretGoal>({ x: null }).current;
  const [silentGone, setSilentGone] = useState<Set<string>>(() => new Set());
  const suggestions = useSuggestionPopover();
  const bodyRef = useRef<HTMLDivElement | null>(null);
  /** 本文の終わりの行（途中の文字・聞き取り中）。 */
  const tailRef = useRef<HTMLDivElement | null>(null);
  const shownPartials = useRef<ShownPartials>({ texts: [], at: 0 });
  useTextReveal({ document, active: recognizing, rate: partialRate, partials: shownPartials });
  const notePartial = (index: number, text: string) => {
    const texts = [...shownPartials.current.texts];
    texts[index] = text;
    shownPartials.current = { texts, at: performance.now() };
  };
  const crossSelection = useCrossSelection(bodyRef);
  /** 文書の操作の結果を待っている（その間の入力は隠し欄に溜める）。 */
  const holding = useRef(false);
  /** 分けた発話と、分けた所。 */
  const splits = useRef(new Map<string, number>());
  const undoCarets = useRef<UndoCaret[]>([]);
  // 親から毎回新しく渡る関数は ref に置き、メモした本文の一覧からも最新を呼ぶ。
  const latest = useRef({ onCommand, onActiveSegment, onEditNote });
  latest.current = { onCommand, onActiveSegment, onEditNote };
  const send = (command: Command) => latest.current.onCommand(command);
  const updates = useDocumentUpdates(document);
  const drafts = useDrafts({
    updates,
    send,
    onEditingChange,
    onCommitted: clearAutoReplaceHints,
    commitDraftsRef,
    readOnly,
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
    if (bodyRef.current?.contains(window.document.activeElement)) return;
    const el = window.document.getElementById(`segment-${followSegmentId}`);
    // 最後の発話なら、その下の行（途中の文字・聞き取り中）まで見せる。
    const last = updates.docRef.current?.segments.at(-1)?.id === followSegmentId;
    const target = (last && tailRef.current) || el;
    target?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [followSegmentId]);
  useFollowTail(bodyRef, tailRef, Boolean(partial ?? listening));
  useRowHeights(bodyRef);

  const { textHost, restorePoints, carry, lastCaret, lastSelection } = useBodySelection({
    bodyRef,
    crossSelection,
    segments: document?.segments,
    readOnly,
    holding,
  });
  useCaretKeeper({ bodyRef, holding, lastSelection, carry, restore: restorePoints });
  useInputGuard(bodyRef, (text) => editing.editSelection(text));

  const caret = useCaretOperation({
    bodyRef,
    crossSelection,
    holding,
    textHost,
    restorePoints,
    onTypedBreak: (rest) => editing.breakAtCaret(rest),
    onNameEdit: (edit) => nameEditing.openNameEditorFor(edit),
    onComposed: (text, started) => editing.editSelection(text, started),
  });
  const context: BodyEditContext = {
    document,
    names,
    readOnly,
    bodyRef,
    crossSelection,
    updates,
    holding,
    withCaret: caret.withCaret,
    flushDrafts: drafts.flushDrafts,
    send,
    splits,
    undoCarets,
    onEdit: clearAutoReplaceHints,
  };
  const editing = bodyEditing(context);
  const { joinAt, mergeSelection } = paragraphJoin(context);
  useEffect(() => {
    if (!apiRef) return undefined;
    apiRef.current = {
      history: (direction) => editing.runHistory(direction),
      selection: () => {
        const points = selectionPoints();
        if (!points) return null;
        const paragraphs = new Set(
          [points.anchor, points.focus].map((p) =>
            textHost(p.segmentId)?.closest("[data-paragraph]"),
          ),
        );
        const root = window.document.createElement("div");
        root.append(window.getSelection()!.getRangeAt(0).cloneContents());
        if (paragraphs.size > 1 || root.querySelector(`[${BREAK_ATTR}]`)) {
          return { ...points, text: "" };
        }
        return { ...points, text: singleLine(hostTexts(root).map((n) => n.data).join("")) };
      },
      lastSelection: () => lastSelection.current,
      restore: restorePoints,
      caretPosition: editing.caretPosition,
      rememberForUndo: () => {
        // 境界へフォーカスを移すと、選択が消える環境がある。
        const last = lastCaret.current;
        const points = selectionPoints() ?? (last && { anchor: last, focus: last });
        const doc = updates.docRef.current;
        const caret = points && doc && { segments: doc.segments, selection: points };
        if (caret) rememberCaret(undoCarets.current, caret);
        return {
          forget: () => {
            undoCarets.current = undoCarets.current.filter((c) => c !== caret);
          },
        };
      },
      reRecognizeSelection: editing.reRecognizeSelection,
      breakParagraph: () => editing.breakAtCaret(),
      splitSpeaker: editing.splitAtCaret,
      selectAll: () => void keys.selectAll(),
      paste: (text) => {
        const target = crossSelection.isCross()
          ? bodyRef.current
          : hostOf(window.getSelection()?.focusNode ?? null);
        if (target) pasteInto(target, text);
      },
      select: (selection, reveal = true) => {
        crossSelection.exit();
        restorePoints(selection);
        if (reveal && bodyRef.current) revealCaret(bodyRef.current, true);
      },
    };
    return () => {
      apiRef.current = null;
    };
  });

  const nameEditing = useNameEditing({
    readOnly,
    showSpeakers,
    request: nameEditRequest,
    updates,
    textHost,
    lastSelection,
    restore: restorePoints,
    onClose: () => setSelected(new Set()),
    onRevert: (back) => editing.runHistory("undo", back),
  });
  const bindings = useContext(ShortcutBindingsContext);
  const keys = bodyKeys({
    document,
    bindings,
    readOnly,
    bodyRef,
    crossSelection,
    caretGoal,
    startComposition: caret.startComposition,
    editSelection: editing.editSelection,
    breakAtCaret: () => editing.breakAtCaret(),
    splitAtCaret: editing.splitAtCaret,
    mergeSelection,
  });
  const clipboard = bodyClipboard({
    document,
    names,
    readOnly,
    crossSelection,
    currentSelectionSpan: keys.currentSelectionSpan,
    editSelection: editing.editSelection,
  });

  /** 段落頭の話者名を押して、その段落の発話を選ぶ。Ctrl・Shift で追加・解除。 */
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
  // 段落・発話の部品へ渡す操作。中身は描画ごとに最新へ差し替え、関数そのものは変えない
  // （変えると、文書が更新されるたびに全部の発話が描き直しになる）。
  actionHandlers.current = {
    commitText: drafts.commitText,
    insertLines: (text) => editing.editSelection(text),
    join: joinAt,
    move: keys.moveInBody,
    noteDirty: drafts.noteDirty,
    activate: (segmentId) => {
      setCurrentSegmentId(segmentId);
      latest.current.onActiveSegment?.(segmentId);
    },
    editNote: (segmentId) => latest.current.onEditNote?.(segmentId),
    selectParagraph,
    startNameEdit: nameEditing.startNameEdit,
    renameParagraph: (segmentIds, original, name) => {
      // 区切ったばかりの段落の名前は見当なので、「その話者の名前を変える」ではなく段落への割り当てにする。
      const guessed = nameEditing.isGuessed();
      if (guessed && original !== "mixed" && names.get(original ?? "") === name.trim()) return;
      onRenameParagraph?.(segmentIds, guessed ? "mixed" : original, name);
    },
    finishNameEdit: nameEditing.finishNameEdit,
    takeTypedName: caret.takeTyped,
  };
  const paragraphsRef = useRef<readonly Paragraph[]>([]);
  const paragraphs = useMemo(
    () => reuseParagraphs(paragraphsRef.current, buildParagraphs(segments, names)),
    [segments, names],
  );
  paragraphsRef.current = paragraphs;
  const blocksRef = useRef<readonly (readonly Paragraph[])[]>([]);
  const blocks = useMemo(() => paragraphBlocks(blocksRef.current, paragraphs), [paragraphs]);
  blocksRef.current = blocks;
  const segmentList = blocks.map((block, i) => (
    <ParagraphBlock
      // 最初のまとまりは、先頭の段落が入れ替わっても作り直さない。
      key={i === 0 ? "first" : block[0]!.id}
      paragraphs={block}
      names={names}
      speakers={speakerList}
      colors={speakerColors}
      showSpeakers={showSpeakers}
      readOnly={readOnly}
      editingParagraph={
        block.some((paragraph) => paragraph.id === nameEditing.editingParagraph)
          ? nameEditing.editingParagraph
          : null
      }
      selected={selected}
      currentSegmentId={
        currentSegmentId !== null &&
        block.some((p) => p.segments.some((segment) => segment.id === currentSegmentId))
          ? currentSegmentId
          : null
      }
      hiddenAutoReplace={hiddenAutoReplace}
      silentGone={silentGone}
      suggestionUi={suggestions.ui}
      caretGoal={caretGoal}
      crossSelect={crossSelection.select}
      drafts={drafts.drafts}
      actions={actions}
    />
  ));

  const applySuggestion = (segmentId: string, suggestionId: string) => {
    if (!document) return;
    clearAutoReplaceHints();
    suggestions.close();
    void drafts
      .flushDrafts()
      .then((ok) =>
        ok
          ? send({
              type: "ApplySuggestion",
              baseDocRevision: updates.docRef.current?.docRevision ?? document.docRevision,
              segmentId,
              suggestionId,
            })
          : REJECTED,
      )
      .then((result) => noteGone(result, suggestionId));
  };
  const dismissSuggestion = (segmentId: string, suggestionId: string) => {
    clearAutoReplaceHints();
    suggestions.close();
    void send({ type: "DismissSuggestion", segmentId, suggestionId }).then((result) =>
      noteGone(result, suggestionId),
    );
  };
  /** もう無い候補だったら、印と小窓から消す。 */
  const noteGone = (result: CommandResult, suggestionId: string) => {
    if (result.status === "rejected" && result.code === "UnknownItem") {
      setSilentGone((current) => new Set(current).add(suggestionId));
    }
  };

  return (
    <section className={styles.pane} aria-label={tr("common.transcription")}>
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
          if (id) drafts.commitLeft(id);
          const next = event.relatedTarget;
          if (next instanceof Node && event.currentTarget.contains(next)) return;
          setCurrentSegmentId(null);
        }}
        onKeyDownCapture={keys.onStructureKeyDown}
        onMouseUp={keys.onBodyMouseUp}
        onContextMenu={(event) => {
          // 話者名などの入力欄は OS のメニューのまま。
          if (!onBodyMenu || isFormField(event.target)) return;
          event.preventDefault();
          // 選んだ文字の上なら、その範囲のまま。ほかの所なら、押した所へキャレットを移す。
          const point = textPointNear(event.currentTarget, event.clientX, event.clientY);
          const selection = window.getSelection();
          const inRange =
            point &&
            selection?.isCollapsed === false &&
            selection.getRangeAt(0).isPointInRange(point.node, point.offset);
          const host = point && hostOf(point.node);
          if (point && host && !inRange) {
            crossSelection.exit();
            host.focus({ preventScroll: true });
            selection?.collapse(point.node, point.offset);
          }
          onBodyMenu({ x: event.clientX, y: event.clientY });
        }}
        onMouseDownCapture={(event) => {
          crossSelection.onMouseDownCapture(event);
          const label = (event.target as Element).closest(`[${BREAK_SPEAKER_ATTR}]`);
          const paragraph = label?.closest<HTMLElement>("[data-paragraph]")?.dataset.paragraph;
          if (!paragraph || event.button !== 0) return;
          // 発話の途中から始まる段落の話者名: 本文に入らず、段落の話者を選ぶ。
          event.preventDefault();
          event.stopPropagation();
          if (!readOnly) nameEditing.startNameEdit(paragraph);
        }}
        onKeyDown={keys.onBodyKeyDown}
        onPaste={clipboard.onBodyPaste}
        onCut={clipboard.onBodyCut}
        onCopy={clipboard.onBodyCopy}
      >
        <textarea
          ref={caret.imeRef}
          className={styles.imeProxy}
          aria-hidden
          tabIndex={-1}
          data-testid="ime-proxy"
          {...caret.proxyProps}
        />
        {banner}
        {segmentList}
        {partial && (
          <div
            ref={tailRef}
            className={styles.paragraph}
            aria-live="polite"
          >
            {showSpeakers && (
              <span className={styles.speakerLabel}>
                <span className={styles.speaker}>{tr("transcript.text")}</span>
                <span className={styles.speakerSep} aria-hidden>
                  {" : "}
                </span>
              </span>
            )}
            <div className={styles.paragraphText}>
              {[partial.text, ...partial.others].map((text, i) => (
                <PartialText
                  key={i}
                  text={text}
                  rate={partialRate}
                  onShown={(shown) => notePartial(i, shown)}
                />
              ))}
            </div>
          </div>
        )}
        {listening && !partial && (
          <div ref={tailRef} className={styles.listening}>
            <span className={styles.listeningDot} aria-hidden />
            {listening === "preparing"
              ? tr("transcript.text2")
              : segments.length === 0
                ? tr("transcript.text3")
                : tr("transcript.text4")}
          </div>
        )}
        {document && document.segments.length === 0 && !partial && empty}
      </div>
      <SuggestionPopover
        popover={suggestions}
        segments={segments}
        silentGone={silentGone}
        readOnly={readOnly}
        onApply={applySuggestion}
        onDismiss={dismissSuggestion}
      />
    </section>
  );
}

/** Partial の本文（文字送り。確定とは独立した表示の演出）。 */
function PartialText({
  text,
  rate,
  onShown,
}: {
  text: string;
  rate: number;
  onShown: (shown: string) => void;
}) {
  const shown = useTypewriter(text, rate);
  const latest = useRef(onShown);
  latest.current = onShown;
  useEffect(() => latest.current(shown), [shown]);
  return (
    <p className={styles.partialText} aria-label={text}>
      {shown}
    </p>
  );
}
