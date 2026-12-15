import type {
  CommandResult,
  Command,
  DocumentView,
  PartialView,
  SegmentView,
  SuggestionView,
  TextSpan,
} from "@desktop-asr/contract";
import { X } from "lucide-react";
import { createPortal } from "react-dom";
import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type ClipboardEvent,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
} from "react";
import { formatClock } from "../app/format.ts";
import { graphemeLength, graphemeOffsetFromCodeUnit } from "../app/textOffsets.ts";
import { markedTextRuns } from "../app/suggestionMarks.ts";
import { primarySpeakerLabel } from "../app/speakerText.ts";
import {
  VOICEPRINT_CONDITIONS,
  voiceprintEnrollBlocker,
} from "../app/voiceprintEligibility.ts";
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
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import { IconButton } from "./IconButton.tsx";
import { SpeakerManager } from "./SpeakerManager.tsx";
import { Toggle } from "./Toggle.tsx";
import { DEFAULT_SEGMENT_GAP } from "../app/segmentGap.ts";
import { DEFAULT_PARTIAL_RATE } from "../app/typewriter.ts";
import {
  moveCaretVertically,
  type CaretGoal,
} from "../app/verticalCaret.ts";
import { useTypewriter } from "../app/useTypewriter.ts";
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
    target instanceof Element ? target.closest("article") : null;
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
}: {
  segment: SegmentView;
  runs: ReturnType<typeof markedTextRuns>;
  editable: boolean;
  suggestions: SuggestionUi;
  caretGoal: CaretGoal;
  onCommit: (segment: SegmentView, text: string) => Promise<boolean>;
  onDirty: (segmentId: string, dirty: boolean) => void;
  onActivate: (segmentId: string) => void;
}) {
  const ref = useRef<HTMLParagraphElement>(null);
  const dirty = useRef(false);
  const pending = useRef<string | null>(null);
  const runsRef = useRef(runs);
  const suggestionsRef = useRef(suggestions);
  const onCommitRef = useRef(onCommit);
  const onDirtyRef = useRef(onDirty);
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
    placeCaret(next, step < 0 ? "end" : "start");
    return true;
  };

  return (
    <p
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
          const next = editablePlainText(host);
          if (next === segment.text) {
            dirty.current = false;
            onDirtyRef.current(segment.id, false);
            return;
          }
          pending.current = next;
          void onCommitRef.current(segment, next).then((ok) => {
            if (!ok) pending.current = null;
          });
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
          return;
        }
        caretGoal.x = null;
        if (action.type === "cross-segment") {
          if (moveCaret(action.step)) event.preventDefault();
        }
      }}
    />
  );
}

export interface TranscriptProps {
  document: DocumentView | null;
  partial: PartialView | null;
  /** Partial の文字送りの速さ（文字/秒、0 は送らない, UX-15）。 */
  partialRate?: number;
  /** 発話と発話のあいだ（px）。右の表示設定。 */
  segmentGap?: number;
  readOnly?: boolean;
  focusSegmentId?: string | null;
  /** FinalCommitted 追従。利用者がスクロールしたら親が clear する。 */
  followSegmentId?: string | null;
  onUserScrollTranscript?: () => void;
  onActiveSegment?: (segmentId: string | null) => void;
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
}

/** Editor / Transcript（APP-04 編集・分割・結合・話者・提案）。 */
export function Transcript({
  document,
  partial,
  partialRate = DEFAULT_PARTIAL_RATE,
  segmentGap = DEFAULT_SEGMENT_GAP,
  readOnly = false,
  focusSegmentId = null,
  followSegmentId = null,
  onUserScrollTranscript,
  onActiveSegment,
  onCommand,
  headerActions,
  footerStart,
  title,
  banner,
  onEditingChange,
}: TranscriptProps) {
  const rate = document?.audio?.sampleRate ?? 16_000;
  const names = useMemo(
    () =>
      new Map((document?.speakers ?? []).map((s) => [s.id, s.name] as const)),
    [document?.speakers],
  );
  const [hiddenAutoReplace, setHiddenAutoReplace] = useState<Set<string>>(
    () => new Set(),
  );
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [currentSegmentId, setCurrentSegmentId] = useState<string | null>(
    null,
  );
  const caretGoal = useRef<CaretGoal>({ x: null }).current;
  const [confirmMerge, setConfirmMerge] = useState(false);
  const [pendingVoiceprint, setPendingVoiceprint] = useState<{
    segmentId: string;
    displayName: string;
  } | null>(null);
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
  const [showSpeakers, setShowSpeakers] = useState(true);
  const [managingSpeakers, setManagingSpeakers] = useState(false);
  const bodyRef = useRef<HTMLDivElement | null>(null);
  const pendingCaret = useRef<{
    token: object;
    kind: "after" | "offset";
    segmentId: string;
    codeUnit: number;
    nextIdBefore: string | null;
    textLengthBefore: number;
  } | null>(null);
  const dirtyIds = useRef(new Set<string>());
  // 親から毎回新しく渡る関数は ref に置き、メモした本文の一覧からも最新を呼ぶ。
  const latest = useRef({ onCommand, onActiveSegment });
  latest.current = { onCommand, onActiveSegment };
  const onEditingChangeRef = useRef(onEditingChange);
  onEditingChangeRef.current = onEditingChange;

  useEffect(() => {
    if (!focusSegmentId) return;
    const el = window.document.getElementById(`segment-${focusSegmentId}`);
    el?.scrollIntoView({ block: "center", behavior: "smooth" });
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
    if (pending.kind === "after") placeCaret(host, "start");
    else placeCaretAt(host, pending.codeUnit);
  }, [document]);

  const clearAutoReplaceHints = () => {
    setHiddenAutoReplace(new Set());
  };

  const noteDirty = (segmentId: string, isDirty: boolean) => {
    const ids = dirtyIds.current;
    if (isDirty) ids.add(segmentId);
    else ids.delete(segmentId);
    onEditingChangeRef.current?.(ids.size > 0);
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

  const editSelection = async (text: string, span?: TextSpan | null) => {
    if (!document || readOnly) return false;
    const range = span ?? currentSelectionSpan();
    if (!range) return false;
    const ids = new Set(segmentsInSpan(document.segments, range));
    if (document.segments.some((s) => ids.has(s.id) && s.locked)) return false;
    clearAutoReplaceHints();
    const result = await latest.current.onCommand({
      type: "CommitSegmentEdit",
      baseDocRevision: document.docRevision,
      ops: [spanEditOp(range, text)],
    });
    if (result.status !== "rejected") window.getSelection()?.removeAllRanges();
    return true;
  };

  /** Segment をまたぐ選択への IME 入力を受ける隠し欄と、その間の選択範囲（UX-04）。 */
  const imeRef = useRef<HTMLTextAreaElement>(null);
  const imeSpanRef = useRef<TextSpan | null>(null);
  const finishIme = (text: string) => {
    const span = imeSpanRef.current;
    imeSpanRef.current = null;
    const proxy = imeRef.current;
    if (proxy) proxy.value = "";
    if (span && text !== "") void editSelection(text, span);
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
    if (
      offset === null ||
      offset <= 0 ||
      offset >= graphemeLength(segment.text)
    ) {
      return;
    }
    const index = document.segments.findIndex((item) => item.id === segment.id);
    const token = {};
    pendingCaret.current = {
      token,
      kind: "after",
      segmentId: segment.id,
      codeUnit: 0,
      nextIdBefore: document.segments[index + 1]?.id ?? null,
      textLengthBefore: segment.text.length,
    };
    void latest.current
      .onCommand({
        type: "SplitSegment",
        baseDocRevision: document.docRevision,
        at: { segmentId: segment.id, offset },
      })
      .then((result) => {
        if (pendingCaret.current?.token !== token) return;
        if (result.status === "rejected") pendingCaret.current = null;
      });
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
    const chunkIds = document.chunks
      .filter((chunk) =>
        chosen.some((segment) => segment.chunkIds.includes(chunk.id)),
      )
      .sort((a, b) => a.start - b.start)
      .map((chunk) => chunk.id);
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
      if (!span || !proxy) return;
      imeSpanRef.current = span;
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
    if (!currentSelectionSpan()) return;
    event.preventDefault();
    void editSelection(printable ? event.key : "");
  };

  const onBodyPaste = (event: ClipboardEvent<HTMLDivElement>) => {
    if (readOnly || inSegmentText(event.target)) return;
    if (!currentSelectionSpan()) return;
    event.preventDefault();
    void editSelection(event.clipboardData.getData("text/plain"));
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

  /** 左の欄（話者・時刻）を押して選ぶ。Ctrl・Shift で複数。 */
  const selectSegment = (segmentId: string, event: MouseEvent) => {
    const multi = event.ctrlKey || event.metaKey || event.shiftKey;
    const next = new Set(multi ? selected : []);
    if (multi && next.has(segmentId)) next.delete(segmentId);
    else next.add(segmentId);
    setSelected(next);
    setCurrentSegmentId(segmentId);
    latest.current.onActiveSegment?.([...next].at(-1) ?? null);
  };

  const assignSpeaker = async (speakerId: string | null) => {
    if (!document || selected.size === 0) return;
    clearAutoReplaceHints();
    await latest.current.onCommand({
      type: "AssignSpeaker",
      baseDocRevision: document.docRevision,
      target: { kind: "segments", segmentIds: [...selected] },
      speakerId,
    });
  };

  const segments = document?.segments ?? [];
  const selectedCount = selected.size;
  const speakers = document?.speakers ?? [];
  const selectedSegment =
    selectedCount === 1
      ? (segments.find((segment) => selected.has(segment.id)) ?? null)
      : null;
  const canAuditionSelectedSegment = Boolean(
    selectedSegment && document?.audio && !selectedSegment.locked,
  );
  const voiceprintBlocker = selectedSegment
    ? voiceprintEnrollBlocker(
        selectedSegment,
        rate,
        Boolean(document?.audio),
        readOnly,
      )
    : "発話を選んでください";
  const canEnrollSelectedVoiceprint = voiceprintBlocker === null;
  const auditionSelectedSegment = async () => {
    if (!selectedSegment || !canAuditionSelectedSegment) return;
    const selectedResult = await latest.current.onCommand({
      type: "SetLoopSegment",
      segmentId: selectedSegment.id,
    });
    if (selectedResult.status === "rejected") return;
    await latest.current.onCommand({
      type: "SetPlaybackMode",
      mode: "segmentLoop",
    });
  };
  const requestVoiceprintEnrollment = () => {
    if (!selectedSegment || !canEnrollSelectedVoiceprint) return;
    const currentName = primarySpeakerLabel(selectedSegment, names);
    const suggestedName = currentName === "未割当" ? "新規話者" : currentName;
    const displayName = window.prompt("声紋の表示名", suggestedName);
    if (!displayName?.trim()) return;
    setPendingVoiceprint({
      segmentId: selectedSegment.id,
      displayName: displayName.trim(),
    });
  };

  // Keep the expensive segment element tree stable when only unrelated document metadata changes.
  // Event handlers read the current revision and callbacks through scalar dependencies/refs.
  const documentRevision = document?.docRevision;
  const segmentList = useMemo(
    () =>
      segments.map((segment) => {
        const isSelected = selected.has(segment.id);
        const isCurrent = segment.id === currentSegmentId;
        const showReplaced =
          Boolean(segment.autoReplaced) && !hiddenAutoReplace.has(segment.id);
        const classes = [
          styles.segment,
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
        const textRuns = markedTextRuns(segment, names, suggestions);
        const speaker = primarySpeakerLabel(segment, names);
        return (
          <article
            id={`segment-${segment.id}`}
            key={segment.id}
            className={classes}
          >
            {showSpeakers && (
              <button
                type="button"
                className={styles.gutter}
                tabIndex={-1}
                aria-pressed={isSelected}
                aria-label={`${speaker} を選択`}
                onClick={(e) => selectSegment(segment.id, e)}
              >
                <span className={styles.speaker}>{speaker}</span>
              </button>
            )}
            <span className={styles.boundary} aria-hidden />
            <div className={styles.content}>
              <SegmentText
                segment={segment}
                runs={textRuns}
                editable={!readOnly && !segment.locked}
                suggestions={suggestionUi.current}
                caretGoal={caretGoal}
                onCommit={(current, text) => commitText(current, text)}
                onDirty={noteDirty}
                onActivate={(segmentId) => {
                  setCurrentSegmentId(segmentId);
                  latest.current.onActiveSegment?.(segmentId);
                }}
              />
              {segment.locked && (
                <span className={styles.lockReason}>再認識でロック</span>
              )}
            </div>
          </article>
        );
      }),
    [
      segments,
      documentRevision,
      selected,
      currentSegmentId,
      caretGoal,
      hiddenAutoReplace,
      silentGone,
      showSpeakers,
      names,
      speakers,
      readOnly,
      rate,
    ],
  );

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
      <div className={styles.toolbar}>
        <h2 className={styles.title}>{title ?? "文字起こし"}</h2>
        {headerActions}
      </div>
      {selectedCount > 0 && (
        <div
          className={styles.selectionBar}
          role="toolbar"
          aria-label="選択した発話の操作"
        >
          <span className={styles.selectionCount}>
            {selectedCount} 件を選択
          </span>
          <Button
            disabled={readOnly || selectedCount < 2}
            title="Ctrl・Shift を押しながら左の欄を押すと複数選べます"
            onClick={() => setConfirmMerge(true)}
          >
            結合
          </Button>
          {selectedSegment && (
            <>
              <Button
                disabled={!canAuditionSelectedSegment}
                title={
                  canAuditionSelectedSegment
                    ? "選択した発話をループ再生して試聴"
                    : "音声があり、再認識ロック中でない発話を選択してください"
                }
                onClick={() => void auditionSelectedSegment()}
              >
                試聴
              </Button>
              <Button
                disabled={!canEnrollSelectedVoiceprint}
                title={
                  voiceprintBlocker === null
                    ? "選択した発話を暗号化声紋ストアへ登録"
                    : `声紋登録できません: ${voiceprintBlocker}`
                }
                onClick={requestVoiceprintEnrollment}
              >
                声紋登録
              </Button>
            </>
          )}
          <label className={styles.speakerSelect}>
            話者
            <select
              value=""
              disabled={readOnly}
              onChange={(e) => {
                const value = e.target.value;
                if (value === "") return;
                void assignSpeaker(value === "__none" ? null : value);
              }}
            >
              <option value="">変更…</option>
              {speakers.map((speaker) => (
                <option key={speaker.id} value={speaker.id}>
                  {speaker.name}
                </option>
              ))}
              <option value="__none">未割当</option>
            </select>
          </label>
          <span className={styles.spacer} />
          <IconButton
            icon={X}
            label="選択を解除"
            onClick={() => setSelected(new Set())}
          />
        </div>
      )}
      <div
        className={[
          styles.body,
          showSpeakers ? "" : styles.noGutter,
        ].join(" ")}
        style={
          { "--segment-gap": `${segmentGap}px` } as CSSProperties
        }
        ref={bodyRef}
        tabIndex={-1}
        onScroll={() => onUserScrollTranscript?.()}
        onBlur={(event) => {
          const next = event.relatedTarget;
          if (next instanceof Node && event.currentTarget.contains(next)) return;
          setCurrentSegmentId(null);
        }}
        onKeyDownCapture={onStructureKeyDown}
        onKeyDown={onBodyKeyDown}
        onPaste={onBodyPaste}
        onCut={onBodyCut}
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
          <article
            className={`${styles.segment} ${styles.partial}`}
            aria-live="polite"
          >
            {showSpeakers && (
              <span className={styles.gutter}>
                <span className={styles.speaker}>認識途中</span>
              </span>
            )}
            <span className={styles.boundary} aria-hidden />
            <PartialText text={partial.text} rate={partialRate} />
          </article>
        )}
        {document && document.segments.length === 0 && !partial && (
          <p className={styles.empty}>
            {document.audio
              ? "まだ文字起こししていません。上の「文字起こし」で始めます。"
              : "音声がありません。ホームの「音声から作成」か、上の録音で始めます。"}
          </p>
        )}
      </div>
      <div className={styles.footer}>
        {footerStart}
        <span className={styles.spacer} />
        <Button
          disabled={!document}
          title="話者の作成・改名・統合・削除・役割"
          onClick={() => setManagingSpeakers(true)}
        >
          話者を管理
        </Button>
        <span className={styles.option}>
          話者
          <Toggle
            checked={showSpeakers}
            label="話者を表示"
            onChange={setShowSpeakers}
          />
        </span>
      </div>

      {managingSpeakers && document && (
        <SpeakerManager
          document={document}
          readOnly={readOnly}
          onCommand={(command) => latest.current.onCommand(command)}
          onClose={() => setManagingSpeakers(false)}
          selectedSegmentIds={[...selected]}
        />
      )}
      {confirmMerge && (
        <ConfirmDialog
          title="選択した発話を結合します"
          body={
            `${selectedCount} 件を 1 つの発話に結合します。\n` +
            "元に戻すで戻せます。再認識中の発話は結合できません。"
          }
          confirmLabel="結合する"
          onCancel={() => setConfirmMerge(false)}
          onConfirm={() => {
            setConfirmMerge(false);
            if (!document) return;
            clearAutoReplaceHints();
            void latest.current
              .onCommand({
                type: "MergeSegments",
                baseDocRevision: document.docRevision,
                segmentIds: [...selected],
              })
              .then(() => setSelected(new Set()));
          }}
        />
      )}
      {pendingVoiceprint &&
        selectedSegment?.id === pendingVoiceprint.segmentId && (
          <ConfirmDialog
            title="声紋を登録します"
            body="この発話の音声から声紋を作成し、このPCの暗号化声紋ストアへ保存します。声紋は他のプロジェクトでも識別に利用できます。"
            details={[
              { label: "登録名", text: pendingVoiceprint.displayName },
              {
                label: "音声範囲",
                text:
                  formatClock(selectedSegment.start, rate) +
                  " – " +
                  formatClock(selectedSegment.end, rate),
              },
              {
                label: "長さ",
                text:
                  (
                    (selectedSegment.end - selectedSegment.start) /
                    rate
                  ).toFixed(2) + " 秒",
              },
              {
                label: "条件",
                text:
                  VOICEPRINT_CONDITIONS +
                  "。満たさないときは登録せず、理由をお知らせします。",
              },
              {
                label: "保存先",
                text: "このPCのASRライブラリ暗号化声紋ストア",
              },
            ]}
            cancelLabel="登録しない"
            confirmLabel="この音声で登録"
            onCancel={() => setPendingVoiceprint(null)}
            onConfirm={() => {
              if (
                !selectedSegment ||
                selectedSegment.id !== pendingVoiceprint.segmentId
              )
                return;
              void latest.current
                .onCommand({
                  type: "EnrollVoiceprint",
                  profileId: null,
                  displayName: pendingVoiceprint.displayName,
                  from: selectedSegment.start,
                  to: selectedSegment.end,
                })
                .then((result) => {
                  if (result.status !== "rejected") {
                    setPendingVoiceprint(null);
                  }
                });
            }}
          />
        )}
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
