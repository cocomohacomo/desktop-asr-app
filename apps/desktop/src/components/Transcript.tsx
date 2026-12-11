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
import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ClipboardEvent,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
} from "react";
import { formatClock } from "../app/format.ts";
import { primarySpeakerLabel, speakerTextParts } from "../app/speakerText.ts";
import {
  VOICEPRINT_CONDITIONS,
  voiceprintEnrollBlocker,
} from "../app/voiceprintEligibility.ts";
import {
  graphemeCaretOffset,
  graphemeLength,
  graphemeOffsetFromCodeUnit,
  graphemeSlice,
} from "../app/textOffsets.ts";
import {
  NON_TEXT_ATTR,
  SEGMENT_TEXT_ATTR,
  pointFromDom,
  segmentsInSpan,
  selectionSpan,
  spanEditOp,
  spanText,
  domPointIn,
  extendStep,
  startsComposition,
} from "../app/documentSelection.ts";
import { minimalSegmentOps } from "../app/textDiff.ts";
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import { IconButton } from "./IconButton.tsx";
import { SpeakerManager } from "./SpeakerManager.tsx";
import { Toggle } from "./Toggle.tsx";
import { DEFAULT_PARTIAL_RATE } from "../app/typewriter.ts";
import { useTypewriter } from "../app/useTypewriter.ts";
import styles from "./Transcript.module.css";

const SUGGESTION_KIND: Record<SuggestionView["kind"], string> = {
  normalized: "正文化",
  correction: "補正",
  homophone: "同音異義",
};

export interface TranscriptProps {
  document: DocumentView | null;
  partial: PartialView | null;
  /** Partial の文字送りの速さ（文字/秒、0 は送らない, UX-15）。 */
  partialRate?: number;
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

function groupSuggestions(
  suggestions: SuggestionView[],
): Map<string, SuggestionView[]> {
  const groups = new Map<string, SuggestionView[]>();
  for (const suggestion of suggestions) {
    const key = `${suggestion.from}:${suggestion.to}`;
    const list = groups.get(key) ?? [];
    list.push(suggestion);
    groups.set(key, list);
  }
  return groups;
}

function excerpt(text: string, from: number, to: number): string {
  return graphemeSlice(text, from, to);
}

/** Editor / Transcript（APP-04 編集・分割・結合・話者・提案）。 */
export function Transcript({
  document,
  partial,
  partialRate = DEFAULT_PARTIAL_RATE,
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
  const [editingId, setEditingId] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  /** 編集を始めた時点の本文と文書 revision。差分と古い revision の判定の基点。 */
  const [editBase, setEditBase] = useState<{
    text: string;
    docRevision: number;
  } | null>(null);
  /** 編集を始めた直後に置くキャレット（隣の Segment へ移ったとき）。 */
  const initialCaretRef = useRef<"start" | "end">("start");
  const caretOffsetRef = useRef<number | null>(0);
  const [caretValid, setCaretValid] = useState(true);
  /** 下書きを残したまま移ろうとした先（確定・破棄・編集に戻るを選ぶまで移らない）。 */
  const [pendingLeave, setPendingLeave] = useState<SegmentView | null>(null);
  const [hiddenAutoReplace, setHiddenAutoReplace] = useState<Set<string>>(
    () => new Set(),
  );
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [confirmMerge, setConfirmMerge] = useState(false);
  const [pendingVoiceprint, setPendingVoiceprint] = useState<{
    segmentId: string;
    displayName: string;
  } | null>(null);
  const [silentGone, setSilentGone] = useState<Set<string>>(() => new Set());
  const [showSpeakers, setShowSpeakers] = useState(true);
  const [showTimes, setShowTimes] = useState(true);
  const [managingSpeakers, setManagingSpeakers] = useState(false);
  const editorRef = useRef<HTMLTextAreaElement | null>(null);
  const bodyRef = useRef<HTMLDivElement | null>(null);
  // 親から毎回新しく渡る関数は ref に置き、メモした本文の一覧からも最新を呼ぶ。
  const latest = useRef({ onCommand, onActiveSegment });
  latest.current = { onCommand, onActiveSegment };
  const editingSegment = editingId
    ? (document?.segments.find((s) => s.id === editingId) ?? null)
    : null;
  const dirty =
    editingSegment !== null && editBase !== null && draft !== editBase.text;
  const onEditingChangeRef = useRef(onEditingChange);
  onEditingChangeRef.current = onEditingChange;
  useEffect(() => {
    onEditingChangeRef.current?.(dirty);
  }, [dirty]);

  useEffect(() => {
    if (!editingId || !document) return;
    const stillThere = document.segments.some((s) => s.id === editingId);
    if (!stillThere) {
      setEditingId(null);
      setDraft("");
      setEditBase(null);
    }
  }, [document, editingId]);

  useEffect(() => {
    const textarea = editorRef.current;
    if (!editingId || !textarea) return;
    const at = initialCaretRef.current === "end" ? textarea.value.length : 0;
    textarea.setSelectionRange(at, at);
  }, [editingId]);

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

  const clearAutoReplaceHints = () => {
    setHiddenAutoReplace(new Set());
  };

  const startEditing = (
    segment: SegmentView,
    caret: "start" | "end" = "start",
  ) => {
    clearAutoReplaceHints();
    initialCaretRef.current = caret;
    setEditingId(segment.id);
    setDraft(segment.text);
    setEditBase({
      text: segment.text,
      docRevision: document?.docRevision ?? 0,
    });
    caretOffsetRef.current = caret === "end" ? graphemeLength(segment.text) : 0;
    setCaretValid(true);
  };

  const beginEdit = (
    segment: SegmentView,
    caret: "start" | "end" = "start",
  ) => {
    if (readOnly || segment.locked) return;
    if (dirty && editingId !== segment.id) {
      // 下書きを黙って捨てない（pen.dev APP-16: 確定・破棄・編集に戻るを選ばせる）。
      setPendingLeave(segment);
      return;
    }
    startEditing(segment, caret);
  };

  const cancelEdit = () => {
    setEditingId(null);
    setDraft("");
    setEditBase(null);
    caretOffsetRef.current = null;
    setCaretValid(true);
  };

  const commitEdit = async (segment: SegmentView) => {
    const base = editBase ?? {
      text: segment.text,
      docRevision: document?.docRevision ?? 0,
    };
    // 全文置換は文字ごとの時刻・話者を失うので、編集開始時点の本文との差分だけを送る。
    // 編集中に届いた Final などはコアが編集開始の revision から合成する。
    const ops = minimalSegmentOps(segment.id, base.text, draft);
    if (!document || ops.length === 0) {
      cancelEdit();
      return true;
    }
    const result = await latest.current.onCommand({
      type: "CommitSegmentEdit",
      baseDocRevision: base.docRevision,
      ops,
    });
    if (result.status === "rejected") return false;
    cancelEdit();
    clearAutoReplaceHints();
    return true;
  };

  /** 前後の編集できる Segment（ロック中は飛ばす）。 */
  const neighbourSegment = (segmentId: string, step: -1 | 1) => {
    const list = document?.segments ?? [];
    let i = list.findIndex((s) => s.id === segmentId) + step;
    while (i >= 0 && i < list.length) {
      if (!list[i]!.locked) return list[i]!;
      i += step;
    }
    return null;
  };

  const onEditorKeyDown = (
    event: KeyboardEvent<HTMLTextAreaElement>,
    segment: SegmentView,
  ) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      void commitEdit(segment);
    } else if (event.key === "Escape") {
      event.preventDefault();
      cancelEdit();
    } else if (
      !dirty &&
      event.shiftKey &&
      extendStep(event.key) &&
      selectAcross(event.currentTarget, segment, event.key)
    ) {
      // 本文の端で Shift+矢印: 編集をやめ、隣の Segment へ続く選択にする（UX-04）。
      event.preventDefault();
    } else if (
      !dirty &&
      !event.shiftKey &&
      (event.key === "ArrowUp" ||
        event.key === "ArrowLeft" ||
        event.key === "ArrowDown" ||
        event.key === "ArrowRight")
    ) {
      // 未確定の変更が無ければ、本文の端から隣の Segment へキャレットを続けて移す。
      const textarea = event.currentTarget;
      const back = event.key === "ArrowUp" || event.key === "ArrowLeft";
      const atEdge = back
        ? textarea.selectionStart === 0 && textarea.selectionEnd === 0
        : textarea.selectionStart === textarea.value.length &&
          textarea.selectionEnd === textarea.value.length;
      if (!atEdge) return;
      const next = neighbourSegment(segment.id, back ? -1 : 1);
      if (!next) return;
      event.preventDefault();
      startEditing(next, back ? "end" : "start");
    }
  };

  /** 編集の後に作る表示中の本文の選択（編集欄が本文に戻ってから DOM に置く）。 */
  const pendingSelectionRef = useRef<{
    anchor: { segmentId: string; codeUnit: number };
    focus: { segmentId: string; codeUnit: number };
  } | null>(null);
  useLayoutEffect(() => {
    const pending = pendingSelectionRef.current;
    if (editingId || !pending) return;
    pendingSelectionRef.current = null;
    const host = (id: string) =>
      bodyRef.current?.querySelector(
        `[${SEGMENT_TEXT_ATTR}="${CSS.escape(id)}"]`,
      );
    const anchorHost = host(pending.anchor.segmentId);
    const focusHost = host(pending.focus.segmentId);
    if (!anchorHost || !focusHost) return;
    const a = domPointIn(anchorHost, pending.anchor.codeUnit);
    const f = domPointIn(focusHost, pending.focus.codeUnit);
    const selection = window.getSelection();
    selection?.setBaseAndExtent(a.node, a.offset, f.node, f.offset);
    (focusHost as HTMLElement).focus({ preventScroll: true });
  }, [editingId]);

  /** 編集欄の端から隣の Segment へ選択を伸ばす。端でなければ false（編集欄の中で選ぶ）。 */
  const selectAcross = (
    textarea: HTMLTextAreaElement,
    segment: SegmentView,
    key: string,
  ) => {
    const back = key === "ArrowUp" || key === "ArrowLeft";
    const caret =
      textarea.selectionDirection === "backward"
        ? textarea.selectionStart
        : textarea.selectionEnd;
    if (back ? caret !== 0 : caret !== textarea.value.length) return false;
    const next = neighbourSegment(segment.id, back ? -1 : 1);
    if (!next) return false;
    const anchor = back ? textarea.selectionEnd : textarea.selectionStart;
    pendingSelectionRef.current = {
      anchor: { segmentId: segment.id, codeUnit: anchor },
      focus: { segmentId: next.id, codeUnit: back ? next.text.length : 0 },
    };
    cancelEdit();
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

  const editSelection = async (text: string, span?: TextSpan | null) => {
    if (!document || readOnly || editingId) return false;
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

  const onBodyKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (editingId || readOnly) return;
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
    if (editingId || readOnly) return;
    if (!currentSelectionSpan()) return;
    event.preventDefault();
    void editSelection(event.clipboardData.getData("text/plain"));
  };

  const onBodyCut = (event: ClipboardEvent<HTMLDivElement>) => {
    if (editingId || readOnly) return;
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
    if (editingId) return;
    const multi = event.ctrlKey || event.metaKey || event.shiftKey;
    const next = new Set(multi ? selected : []);
    if (multi && next.has(segmentId)) next.delete(segmentId);
    else next.add(segmentId);
    setSelected(next);
    latest.current.onActiveSegment?.([...next].at(-1) ?? null);
  };

  /** 編集中のカーソルの位置で分割する（編集中の文字は先に確定しない）。 */
  const splitAtCaret = async (segment: SegmentView) => {
    if (!document) return;
    const textarea = editorRef.current;
    const caret = textarea
      ? graphemeOffsetFromCodeUnit(draft, textarea.selectionStart)
      : 0;
    if (
      draft !== segment.text ||
      caret === null ||
      caret <= 0 ||
      caret >= graphemeLength(segment.text)
    )
      return;
    clearAutoReplaceHints();
    const result = await latest.current.onCommand({
      type: "SplitSegment",
      baseDocRevision: document.docRevision,
      at: { segmentId: segment.id, offset: caret },
    });
    if (result.status !== "rejected") cancelEdit();
  };

  const updateCaretOffset = (
    text: string,
    selectionStart: number,
    selectionEnd: number,
  ) => {
    const offset = graphemeCaretOffset(text, selectionStart, selectionEnd);
    caretOffsetRef.current = offset;
    setCaretValid(offset !== null);
  };

  const assignSpeakerAtCaret = async (
    segment: SegmentView,
    speakerId: string | null,
  ) => {
    const caretOffset = caretOffsetRef.current;
    if (
      !document ||
      caretOffset === null ||
      segment.locked ||
      readOnly ||
      draft !== segment.text
    )
      return;
    clearAutoReplaceHints();
    await latest.current.onCommand({
      type: "AssignSpeaker",
      baseDocRevision: document.docRevision,
      target: {
        kind: "spanAt",
        at: { segmentId: segment.id, offset: caretOffset },
      },
      speakerId,
    });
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
        const editing = editingId === segment.id;
        const isSelected = selected.has(segment.id);
        const showReplaced =
          Boolean(segment.autoReplaced) &&
          !hiddenAutoReplace.has(segment.id) &&
          !editing;
        const classes = [
          styles.segment,
          segment.locked ? styles.locked : "",
          segment.editProtected ? styles.protected : "",
          showReplaced ? styles.replaced : "",
          isSelected ? styles.selected : "",
          editing ? styles.editing : "",
        ]
          .filter(Boolean)
          .join(" ");
        const groups = groupSuggestions(
          segment.suggestions.filter((s) => !silentGone.has(s.id)),
        );
        const speaker = primarySpeakerLabel(segment, names);
        const textParts = speakerTextParts(segment, names);
        return (
          <article
            id={`segment-${segment.id}`}
            key={segment.id}
            className={classes}
          >
            {(showSpeakers || showTimes) && (
              <button
                type="button"
                className={styles.gutter}
                aria-pressed={isSelected}
                aria-label={`${speaker} ${formatClock(segment.start, rate)} を選択`}
                disabled={Boolean(editingId)}
                onClick={(e) => selectSegment(segment.id, e)}
              >
                {showSpeakers && (
                  <span className={styles.speaker}>
                    <span className={styles.marker} aria-hidden />
                    {speaker}
                  </span>
                )}
                {showTimes && (
                  <span className={styles.time}>
                    {formatClock(segment.start, rate)}
                  </span>
                )}
              </button>
            )}
            <span className={styles.boundary} aria-hidden />
            <div className={styles.content}>
              {editing ? (
                <>
                  <textarea
                    ref={editorRef}
                    className={styles.editor}
                    value={draft}
                    aria-label="発話を編集"
                    onChange={(e) => {
                      setDraft(e.target.value);
                      updateCaretOffset(
                        e.target.value,
                        e.currentTarget.selectionStart,
                        e.currentTarget.selectionEnd,
                      );
                    }}
                    onSelect={(e) => {
                      updateCaretOffset(
                        e.currentTarget.value,
                        e.currentTarget.selectionStart,
                        e.currentTarget.selectionEnd,
                      );
                    }}
                    onKeyDown={(e) => onEditorKeyDown(e, segment)}
                    autoFocus
                  />
                  <div className={styles.actions}>
                    <Button
                      variant="primary"
                      onClick={() => void commitEdit(segment)}
                    >
                      確定（Enter）
                    </Button>
                    <Button onClick={cancelEdit}>破棄（Esc）</Button>
                    <Button
                      disabled={draft !== segment.text}
                      title={
                        draft !== segment.text
                          ? "先に確定してから分割してください"
                          : "カーソルの位置で 2 つに分けます"
                      }
                      onClick={() => void splitAtCaret(segment)}
                    >
                      カーソル位置で分割
                    </Button>
                    <label className={styles.speakerSelect}>
                      カーソル位置の話者
                      <select
                        aria-label="カーソル位置の話者を変更"
                        value=""
                        disabled={
                          readOnly ||
                          segment.locked ||
                          draft !== segment.text ||
                          !caretValid
                        }
                        title={
                          draft !== segment.text
                            ? "先に本文を確定してから話者を変更してください"
                            : !caretValid
                              ? "カーソルを文字の境界に移動してください"
                              : "カーソル位置の話者spanだけを変更します"
                        }
                        onChange={(e) => {
                          const value = e.target.value;
                          if (value === "") return;
                          void assignSpeakerAtCaret(
                            segment,
                            value === "__none" ? null : value,
                          );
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
                    <span className={styles.draftHint}>
                      別のセグメントに移る前に、確定または破棄
                    </span>
                  </div>
                </>
              ) : (
                <p
                  {...{ [SEGMENT_TEXT_ATTR]: segment.id }}
                  className={styles.text}
                  tabIndex={readOnly || segment.locked ? -1 : 0}
                  role="button"
                  aria-label="発話を編集"
                  onDoubleClick={() => beginEdit(segment)}
                  onKeyDown={(event) => {
                    if (readOnly || segment.locked) return;
                    if (event.key === "Enter" || event.key === "F2") {
                      event.preventDefault();
                      beginEdit(segment);
                    }
                  }}
                  title={
                    segment.locked
                      ? "再認識中のため編集できません"
                      : "ダブルクリック・Enter・F2 で編集"
                  }
                >
                  {textParts.map((part, index) => (
                    <span key={index}>
                      {part.speaker &&
                        segment.speakerSpans.length > 1 &&
                        textParts[index - 1]?.speaker !== part.speaker && (
                          <span
                            className={styles.inlineSpeaker}
                            {...{ [NON_TEXT_ATTR]: "" }}
                          >
                            {part.speaker}
                          </span>
                        )}
                      {part.text}
                    </span>
                  ))}
                </p>
              )}
              {!editing && segment.locked && (
                <span className={styles.lockReason}>再認識でロック</span>
              )}
              {showReplaced && segment.autoReplaced && (
                <span className={styles.hint}>
                  自動で
                  {segment.autoReplaced.kind === "normalized"
                    ? "正文化"
                    : "補正"}
                  しました（元に戻すで戻せます）
                </span>
              )}
              {[...groups.entries()].map(([key, items]) => {
                const sample = items[0]!;
                return (
                  <div key={key} className={styles.suggestions}>
                    {items.map((suggestion) => (
                      <span key={suggestion.id} className={styles.chip}>
                        <span className={styles.chipKind}>
                          {SUGGESTION_KIND[suggestion.kind]}
                        </span>
                        「
                        {excerpt(segment.text, suggestion.from, suggestion.to)}
                        」→「
                        {suggestion.replacement}」
                        <Button
                          variant="primary"
                          disabled={
                            documentRevision === undefined || segment.locked
                          }
                          onClick={() => {
                            if (documentRevision === undefined) return;
                            clearAutoReplaceHints();
                            void latest.current
                              .onCommand({
                                type: "ApplySuggestion",
                                baseDocRevision: documentRevision,
                                segmentId: segment.id,
                                suggestionId: suggestion.id,
                              })
                              .then((result) => {
                                if (
                                  result.status === "rejected" &&
                                  result.code === "UnknownItem"
                                ) {
                                  setSilentGone((current) =>
                                    new Set(current).add(suggestion.id),
                                  );
                                }
                              });
                          }}
                        >
                          適用
                        </Button>
                        <Button
                          disabled={!document || segment.locked}
                          onClick={() => {
                            clearAutoReplaceHints();
                            void latest.current
                              .onCommand({
                                type: "DismissSuggestion",
                                segmentId: segment.id,
                                suggestionId: suggestion.id,
                              })
                              .then((result) => {
                                if (
                                  result.status === "rejected" &&
                                  result.code === "UnknownItem"
                                ) {
                                  setSilentGone((current) =>
                                    new Set(current).add(suggestion.id),
                                  );
                                }
                              });
                          }}
                        >
                          取り下げ
                        </Button>
                      </span>
                    ))}
                    {items.length > 1 && (
                      <span className={styles.hint}>
                        同じ箇所の候補 {items.length} 件（{sample.from}–
                        {sample.to} 文字目）
                      </span>
                    )}
                  </div>
                );
              })}
            </div>
          </article>
        );
      }),
    [
      segments,
      documentRevision,
      editingId,
      draft,
      selected,
      hiddenAutoReplace,
      silentGone,
      showSpeakers,
      showTimes,
      names,
      speakers,
      caretValid,
      readOnly,
      rate,
    ],
  );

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
          showSpeakers || showTimes ? "" : styles.noGutter,
        ].join(" ")}
        ref={bodyRef}
        tabIndex={-1}
        onScroll={() => onUserScrollTranscript?.()}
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
            {(showSpeakers || showTimes) && (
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
        <span className={styles.option}>
          時刻
          <Toggle
            checked={showTimes}
            label="時刻を表示"
            onChange={setShowTimes}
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
      {pendingLeave && editingSegment && (
        <ConfirmDialog
          title="未確定の本文編集があります"
          body="現在の Segment を離れる操作はまだ実行していません。"
          details={[
            {
              label: "対象",
              text: `${formatClock(editingSegment.start, rate)} · 編集中の Segment`,
            },
            {
              label: "変更",
              text: "確定で今回の編集を適用。破棄では今回の未確定入力だけを破棄し、元の確定本文は保持します。",
            },
            {
              label: "取り消し",
              text: "確定後はセッション内で元に戻せます。「編集に戻る」では入力を保持します。",
            },
          ]}
          cancelLabel="編集に戻る"
          secondaryLabel="破棄して移動"
          confirmLabel="確定して移動"
          onCancel={() => setPendingLeave(null)}
          onSecondary={() => {
            const target = pendingLeave;
            setPendingLeave(null);
            startEditing(target);
          }}
          onConfirm={() => {
            const target = pendingLeave;
            setPendingLeave(null);
            void commitEdit(editingSegment).then((ok) => {
              if (!ok) return;
              startEditing(target);
            });
          }}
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
