import type { SegmentView } from "@desktop-asr/contract";
import {
  useEffect,
  useLayoutEffect,
  useRef,
  type KeyboardEvent,
  type RefObject,
} from "react";
import {
  breakSide,
  editablePlainText,
  hostBody,
  hostTexts,
  placeCaretAt,
  sameBody,
  segmentHosts,
  separated,
  type CaretMove,
} from "../app/bodyCaret.ts";
import { pastedLines } from "../app/bodyText.ts";
import { SEGMENT_TEXT_ATTR, pointFromDom } from "../app/documentSelection.ts";
import { decideEditKey, keyInput } from "../app/editKeyPolicy.ts";
import type { markedTextRuns } from "../app/suggestionMarks.ts";
import { graphemes, nextBoundary, previousBoundary } from "../app/textOffsets.ts";
import type { DraftCommits } from "../app/useDrafts.ts";
import type { CrossSelect } from "../app/useCrossSelection.ts";
import { moveCaretVertically, type CaretGoal } from "../app/verticalCaret.ts";
import { paintTextRuns, type SuggestionUi } from "./paintTextRuns.ts";
import styles from "./Transcript.module.css";
import { tr } from "../i18n.ts";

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
    { node: target, offset: forward ? nextBoundary(target.data, 0) : previousBoundary(target.data, target.length) },
  );
  return true;
}

/** 上下キーで伸ばした選択が別の発話か段落に届いたら、本文側の選択に切り替える。 */
function adoptCrossSelection(host: HTMLElement, select: CrossSelect) {
  const selection = host.ownerDocument.getSelection();
  if (!selection?.anchorNode || !selection.focusNode) return;
  const anchor = { node: selection.anchorNode, offset: selection.anchorOffset };
  const focus = { node: selection.focusNode, offset: selection.focusOffset };
  if (separated(anchor, focus)) select(anchor, focus);
}

/**
 * 未確定の入力を確定する関数を置き場へ入れ、外す関数を返す。
 * どちらも発話が消えるまで残る。部品の中で作ると、発話が現れたときの文書全体を抱え込み、
 * 発話が増えるほどメモリを使う（3 時間の文字起こしで数百 MB）ので、部品の外で作る。
 */
function registerDraft(
  drafts: DraftCommits,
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
export function SegmentText({
  segment,
  runs,
  editable,
  suggestions,
  caretGoal,
  onCommit,
  onDirty,
  onActivate,
  onPasteLines,
  onJoin,
  onMove,
  crossSelect,
  drafts,
}: {
  /** 未確定の入力を確定する関数の置き場（発話の id ごと）。 */
  drafts: DraftCommits;
  crossSelect: CrossSelect;
  /** 複数行の貼り付け。 */
  onPasteLines: (text: string) => void;
  /** 先頭の Backspace・末尾の Delete: 境目の向こうを消す・段落をつなげる。 */
  onJoin: (host: HTMLElement, direction: -1 | 1, word: boolean) => void;
  /** Home/End・Ctrl+矢印・PageUp/Down。 */
  onMove: (move: CaretMove, extend: boolean) => void;
  segment: SegmentView;
  runs: ReturnType<typeof markedTextRuns>;
  editable: boolean;
  suggestions: SuggestionUi;
  caretGoal: CaretGoal;
  onCommit: (
    segment: SegmentView,
    text: string,
    starts: readonly number[],
  ) => Promise<boolean>;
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
    if (dirty.current && !sameBody(host, segment)) return;
    setDirty(false);
    paintTextRuns(host, segment, runs, suggestionsRef.current);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [segment, runs]);

  /** 入力を文書へ入れる。待つ間に続きが打たれていれば、それも入れる。 */
  const sendDraft = async () => {
    for (let round = 0; round < 5; round += 1) {
      const host = ref.current;
      if (!host) return true;
      if (sameBody(host, segmentRef.current)) {
        setDirty(false);
        return true;
      }
      const { text, starts } = hostBody(host);
      pending.current = text;
      if (!(await onCommitRef.current(segmentRef.current, text, starts))) {
        pending.current = null;
        return false;
      }
      closeTyping(host);
    }
    // 待つたびに続きが打たれた: 入れ終えていなければ、続きの操作へ進ませない。
    const host = ref.current;
    return !host || sameBody(host, segmentRef.current);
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

  const crossEdge = (step: -1 | 1, inner: number | null) => {
    const host = ref.current;
    if (!host) return false;
    // 発話の途中の段落の境目: 向こう側の段落の端へ。
    if (inner !== null) {
      placeCaretAt(host, inner, step > 0);
      return true;
    }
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
      title={segment.locked ? tr("segmentText.title") : undefined}
      onMouseDown={() => {
        caretGoal.x = null;
      }}
      onFocus={() => onActivate(segment.id)}
      onInput={(event) => {
        const host = event.currentTarget;
        const changed = !sameBody(host, segment);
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
        const lines = pastedLines(event);
        if (lines.length === 0) return;
        if (lines.length > 1) {
          onPasteLines(lines.join("\n"));
          return;
        }
        event.currentTarget.ownerDocument.execCommand(
          "insertText",
          false,
          lines[0],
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
        const side = inThis && point ? breakSide(host, point) : null;
        const action = decideEditKey({
          surface: "segment",
          ...keyInput(event, event.nativeEvent.isComposing),
          hasRange: !collapsed,
          inSegmentText: true,
          inField: false,
          typing: true,
          readOnly: !editable,
          shortcut: "none",
          atStart: side === "start" || Boolean(inThis && point?.codeUnit === 0),
          atEnd: side === "end" || Boolean(inThis && point?.codeUnit === length),
          keyCode: event.keyCode,
        });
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
          if (crossEdge(action.step, side && point ? point.codeUnit : null)) event.preventDefault();
        }
      }}
    />
  );
}
