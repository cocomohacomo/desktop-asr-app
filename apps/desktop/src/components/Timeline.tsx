import type {
  ChunkEdge,
  DocumentView,
  RecognitionLock,
  SampleSpan,
} from "@desktop-asr/contract";
import { Minus, Plus } from "lucide-react";
import {
  memo,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type RefObject,
} from "react";
import type React from "react";
import { flushSync } from "react-dom";
import { formatShort } from "../app/format.ts";
import { type CaretTimeStore, useCaretPosition } from "../app/caretTime.ts";
import { movedSpan, trimTarget, type TrimEdge } from "../app/trim.ts";
import { primarySpeakerLabel } from "../app/speakerText.ts";
import {
  anchoredScroll,
  bandColor,
  chunkEdgeRange,
  chunkEdgeStep,
  chunkIndexAt,
  type ChunkEdgeRange,
  formatDelta,
  formatPrecise,
  samplesAtY,
  clampZoom,
  pxPerSecond,
  saveTimelineZoom,
  speakerColorIndex,
  tickStepSeconds,
  bandLanes,
  formatClockTick,
  formatTick,
  TIMELINE_DEFAULT_ZOOM,
  TIMELINE_PAD as PAD,
  TIMELINE_ZOOM_PX_PER_SEC,
  timelineY,
  segmentAtTime,
  visibleRange,
} from "../app/timelineView.ts";
import { headingLine } from "../app/transcriptExport.ts";
import type { EditMode } from "../app/timelineEdit.ts";
import { useShortcutHint } from "../app/shortcutHints.tsx";
import { type StreamStore, useStreamValue } from "../app/useStreamVisuals.ts";
import { CaretMenu } from "./CaretMenu.tsx";
import { IconButton } from "./IconButton.tsx";
import { MenuItems } from "./PopoverButton.tsx";
import { NewChunkPanel, NewChunkRange, useNewChunk, useNewChunkKeys } from "./TimelineNewChunk.tsx";
import { GuideKeys, TimelineCursor, TimelineEditGuide, useTimelineEdit, type TimelineSelection } from "./TimelineEdit.tsx";
import { TimelineTrim } from "./TimelineTrim.tsx";
import { useRangeQueue } from "../app/useRangeQueue.ts";
import { shortestChunk } from "../app/newChunk.ts";
import editStyles from "./TimelineEdit.module.css";
import { useFollowPlayback } from "../app/useFollowPlayback.ts";
import styles from "./Timeline.module.css";
import { CHUNK_EDGE_MS } from "../app/limits.ts";
import { SHORTCUT_NOTES } from "../app/shortcutNotes.ts";
import { tr } from "../i18n.ts";

/** 時刻の数字の右の幅（px）: 目盛りの印 6 + 帯 12 + 右の余白 7。 */
const BAND_AREA = 25;

export interface TimelineProps {
  document: DocumentView | null;
  store: StreamStore;
  /** 目盛りを録音時刻（実際の時刻）で出す。 */
  clock?: boolean;
  /** 録音を始めた時刻（その日の 0 時からの秒）。分からなければ null。 */
  startClock?: number | null;
  onToggleClock?: () => void;
  /** 録音開始時刻を入れる所を開く（変えられないときは渡さない）。 */
  onSetStart?: () => void;
  /** カーソル直後の文字が鳴り始める位置。 */
  caretTime: CaretTimeStore;
  zoom: number;
  onZoomChange: (zoom: number) => void;
  activeSegmentId: string | null;
  selectedSegments: ReadonlySet<string>;
  /** その位置（サンプル）へ移る。 */
  onSeek: (position: number) => void;
  /** 帯を押した: 本文のそのセグメントへ移る。 */
  onJumpToSegment: (segmentId: string) => void;
  /** スクロールする要素（本文との連動・引出線が使う）。 */
  scrollRef?: RefObject<HTMLDivElement | null>;
  readOnly: boolean;
  recognitionLocks: readonly RecognitionLock[];
  /** チャンク境界を動かして前後を再認識する。拒否されたら理由を返す。 */
  onMoveBoundary: (chunkId: string, edge: ChunkEdge, to: number) => Promise<string | null>;
  /** 発話境界（同じチャンクの隣り合う発話のあいだ）の時刻を直す（W1-3）。拒否されたら理由を返す。 */
  onMoveSegmentBoundary: (segmentId: string, to: number) => Promise<string | null>;
  /** 文字の無い所に新しいチャンクを作る（`text` が無ければ認識して）。拒否されたら理由を返す。 */
  onCreateChunk: (span: SampleSpan, text: string | null) => Promise<string | null>;
  /** 作れない理由（録音中・読み取り専用など）と、認識だけができない理由。 */
  createBlocked: string | null;
  recognizeBlocked: string | null;
  recognizing: boolean;
  /** 音声の前後を切り取れない理由（録音中・読み取り専用など）。 */
  trimBlocked: string | null;
  /** 残す範囲を決める（null は切り取りをやめる）。 */
  onTrim: (keep: SampleSpan | null) => void;
  /** 編集する対象。 */
  mode: EditMode;
  onModeChange: (mode: EditMode) => void;
  /** 再生している。 */
  playing: boolean;
  /** 鳴らす対象のセグメント。 */
  playingSegmentId: string | null;
  /** タイムライン編集で選んだ区間が変わった。 */
  onSelectUnit: (selection: TimelineSelection) => void;
  /** タイムライン編集から本文へ戻る。`segmentId` があれば、その先頭へ。 */
  onExitTimeline: (segmentId: string | null) => void;
  onMergeSelection: (selection: TimelineSelection) => void;
  /** 範囲の中の文字を消す。 */
  onClearRange: (span: SampleSpan) => void;
  /** 範囲を 1 つのチャンクに切り出して認識する。拒否されたら理由を返す。 */
  onRecut: (span: SampleSpan) => Promise<string | null>;
  /** その時刻で、発話とチャンクを分ける。 */
  onSplit: (at: number) => Promise<string | null>;
  /** 頼んだ範囲が本文に入った。 */
  onRegistered: (segmentId: string) => void;
  /** 範囲を認識に出せない理由（読み取り専用・録音中など。ほかの認識の間は順番を待つ）。 */
  rangeBlocked: string | null;
  onCopySelection: (selection: TimelineSelection) => void;
  /** 重ねて出したもの（新しいチャンク・切り取り）から本文へ戻る（Esc）。 */
  onExitBoundary: () => void;
  /** 本文から、重ねて出すものへ移る直前。 */
  onEnterBoundary: () => void;
  apiRef?: RefObject<TimelineApi | null>;
}

/** 外から呼ぶ操作（ショートカット）。 */
export interface TimelineApi {
  /** タイムライン編集に入る・本文へ戻る。 */
  enter: () => void;
  exit: () => void;
  /** 近くの端をつかむ（セグメント編集なら、タイムライン編集に入って）。 */
  focusNearestBoundary: () => void;
  /** 前後のチャンクへ移り、その区間を返す。 */
  step: (direction: -1 | 1) => TimelineSelection | null;
  /** タイムライン編集で選んでいる区間。セグメント編集なら null。 */
  selection: () => TimelineSelection | null;
  /** タイムライン編集のカーソルの時刻。セグメント編集なら null。 */
  cursor: () => number | null;
  focusCursor: () => void;
  /** 範囲を 1 つのチャンクに切り出し、順番に認識する。 */
  recognize: (span: SampleSpan) => void;
  /** 最後に頼んだ認識を取り消して、その範囲を選び直す。動いている認識を止める必要があれば "running"。 */
  takeBack: () => "waiting" | "running" | null;
  /** カーソルにいちばん近い、文字の無い所に新しいチャンクを作る範囲を出す。 */
  openNewChunk: () => void;
  /** カーソルのあるチャンクの始まり・終わりを仮に動かす。離すまで決めない。 */
  nudgeChunkEdge: (edge: ChunkEdge, direction: -1 | 1, repeat: boolean) => void;
  /** 1 段ずつ拡大（1）・縮小（-1）する。0 なら既定の拡大率に戻す。 */
  zoomBy: (step: -1 | 0 | 1) => void;
  /** 仮に動かした端を決めて再認識する・やめる。 */
  commitChunkEdge: () => void;
  cancelChunkEdge: () => void;
}

/** キーで仮に動かしているチャンクの端。 */
interface EdgeDraft extends ChunkEdgeRange {
  to: number;
}

/** 表示範囲の外にも描いておく高さ（px）。 */
const OVERSCAN = 400;
/** つまみ（押しても、選んだりスクロールしたりしない）。 */
const HANDLES = "[data-timeline-edge], [data-trim-edge], [data-new-chunk-edge]";
/** これだけ動かしたらドラッグでスクロールとみなす（px）。 */
const DRAG_THRESHOLD = 4;

/** タイムラインのスクロール位置をよそから変えたときに送る通知（その場で帯を描き直す）。 */
export const TIMELINE_SCROLLED_EVENT = "timeline-scrolled";

/**
 * 縦タイムライン（APP-01 v3.0, 波形ビューの代わり）。
 * 縦軸が時間で、セグメントを話者の色の帯で描く。話者と色の対応は本文への引出線で示す。
 * Ctrl+ホイールとキー（MainEditor が呼ぶ）で拡大・縮小・元に戻す。帯を押すと本文のその発話へ。
 */
export function Timeline({
  document,
  store,
  clock = false,
  startClock = null,
  onToggleClock,
  onSetStart,
  caretTime,
  zoom,
  onZoomChange,
  activeSegmentId,
  selectedSegments,
  onSeek,
  onJumpToSegment,
  scrollRef: outerScrollRef,
  readOnly,
  recognitionLocks,
  onMoveBoundary,
  onMoveSegmentBoundary,
  onCreateChunk,
  createBlocked,
  recognizeBlocked,
  recognizing,
  trimBlocked,
  onTrim,
  mode,
  onModeChange,
  playing,
  playingSegmentId,
  onSelectUnit,
  onExitTimeline,
  onMergeSelection,
  onClearRange,
  onRecut,
  onSplit,
  onRegistered,
  rangeBlocked,
  onCopySelection,
  onExitBoundary,
  onEnterBoundary,
  apiRef,
}: TimelineProps) {
  const zoomInHint = useShortcutHint(tr("timeline.zoomInHintUseShortcutHint"), "zoomIn");
  const zoomOutHint = useShortcutHint(tr("timeline.zoomOutHintUseShortcutHint"), "zoomOut");
  const ownScrollRef = useRef<HTMLDivElement>(null);
  const scrollRef = outerScrollRef ?? ownScrollRef;
  const [view, setView] = useState({ top: 0, height: 600 });
  const rate = document?.audio?.sampleRate ?? 16_000;
  const pps = pxPerSecond(zoom);
  const segments = document?.segments ?? [];
  const speakers = document?.speakers ?? [];
  const colors = useMemo(() => speakerColorIndex(speakers), [speakers]);
  const names = useMemo(
    () => new Map(speakers.map((s) => [s.id, s.name] as const)),
    [speakers],
  );
  const totalSamples = Math.max(
    document?.audio?.totalSamples ?? 0,
    segments.at(-1)?.end ?? 0,
  );
  const lanes = useMemo(() => bandLanes(segments, rate), [segments, rate]);
  const toY = (samples: number) => timelineY(samples, rate, pps);
  const height = toY(totalSamples) + PAD;

  // 拡大・縮小: 基準の位置（ポインタ、キーなら上から 1/3）の時刻を保つ。
  const pendingAnchor = useRef<{ y: number; fromPps: number } | null>(null);
  const zoomTo = (next: number, anchorY?: number) => {
    const clamped = clampZoom(next);
    if (clamped === zoom) return;
    const el = scrollRef.current;
    pendingAnchor.current = {
      y: anchorY ?? (el ? el.clientHeight / 3 : 0),
      fromPps: pps,
    };
    onZoomChange(clamped);
    saveTimelineZoom(clamped);
  };
  const zoomRef = useRef(zoomTo);
  zoomRef.current = zoomTo;
  useLayoutEffect(() => {
    const el = scrollRef.current;
    const anchor = pendingAnchor.current;
    if (!el || !anchor) return;
    pendingAnchor.current = null;
    el.scrollTop =
      anchoredScroll(el.scrollTop - PAD, anchor.y, anchor.fromPps, pps) + PAD;
  }, [pps]);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    // 描いている範囲（前後に表示の高さ以上の余白がある）。スクロールのたびに描き直すと
    // 本文との連動・ドラッグでコマが落ちてちらつくので、余白の半分を越えて動いたときだけ描き直す。
    let drawn = { top: -Infinity, height: 0 };
    const stale = () =>
      el.clientHeight !== drawn.height ||
      Math.abs(el.scrollTop - drawn.top) > Math.max(OVERSCAN, el.clientHeight) / 2;
    const update = () => {
      drawn = { top: el.scrollTop, height: el.clientHeight };
      setView(drawn);
    };
    // スクロールの通知は描画の前に来る。描き直すときはその場で描いて、帯が 1 コマ遅れて空かないようにする。
    const onScroll = () => {
      if (stale()) flushSync(update);
    };
    const onWheel = (event: WheelEvent) => {
      if (!event.ctrlKey && !event.metaKey) return;
      event.preventDefault();
      const rect = el.getBoundingClientRect();
      const step = event.deltaY < 0 ? 1 : -1;
      zoomRef.current(currentZoom.current + step, event.clientY - rect.top);
    };
    const resize = new ResizeObserver(update);
    resize.observe(el);
    el.addEventListener("scroll", onScroll, { passive: true });
    // 本文との連動でスクロール位置が変わったとき（scroll の通知は次のコマまで来ない）。
    // 描画中（レイアウトの効果の中）から送られることもあるので、終わってから描画の前に描き直す。
    const onScrolled = () => queueMicrotask(onScroll);
    el.addEventListener(TIMELINE_SCROLLED_EVENT, onScrolled);
    el.addEventListener("wheel", onWheel, { passive: false });
    update();
    return () => {
      resize.disconnect();
      el.removeEventListener("scroll", onScroll);
      el.removeEventListener(TIMELINE_SCROLLED_EVENT, onScrolled);
      el.removeEventListener("wheel", onWheel);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const currentZoom = useRef(zoom);
  currentZoom.current = zoom;

  const jumpRef = useRef({ onJumpToSegment, onSeek });
  jumpRef.current = { onJumpToSegment, onSeek };
  const onJump = useMemo(
    () => (segmentId: string, start: number) => {
      jumpRef.current.onJumpToSegment(segmentId);
      jumpRef.current.onSeek(start);
    },
    [],
  );

  const chunks = document?.chunks ?? [];
  const narrow = useNarrowWindow();
  const [boundaryError, setBoundaryError] = useState<string | null>(null);
  const repeats = useRef(0);
  /** `from`〜`to` が見えるようにする（もう見えていれば動かさない）。 */
  const reveal = (from: number, to: number) => {
    const el = scrollRef.current;
    if (!el) return;
    const [top, bottom] = [toY(from), toY(to)];
    const room = Math.min(24, el.clientHeight / 4);
    if (from === to) {
      // カーソルは、本文と同じく見えなくなる分だけ送る。
      if (top < el.scrollTop + room) el.scrollTop = Math.max(0, top - room);
      else if (top > el.scrollTop + el.clientHeight - room) el.scrollTop = top - el.clientHeight + room;
      return;
    }
    const fits = bottom - top <= el.clientHeight - room * 2;
    if (top >= el.scrollTop + room && (!fits || bottom <= el.scrollTop + el.clientHeight - room)) {
      if (top <= el.scrollTop + el.clientHeight - room) return;
    }
    el.scrollTop = Math.max(0, fits ? (top + bottom - el.clientHeight) / 2 : top - room);
  };

  // ---- 文字の無い所に新しいチャンクを作る ----
  /** モードに入ったときに選ぶ所: 本文のカーソル、無ければ再生位置。 */
  const startAt = () => {
    const active = segments.find((s) => s.id === activeSegmentId);
    return caretTime.get() ?? active?.start ?? store.get().playbackPosition;
  };
  const recognize = useRef((_span: SampleSpan): boolean => false);
  const edit = useTimelineEdit({
    mode,
    document,
    rate,
    total: totalSamples,
    readOnly,
    locks: recognitionLocks,
    reveal,
    onMode: onModeChange,
    onSelect: onSelectUnit,
    onMoveEdge: onMoveBoundary,
    onMoveInner: onMoveSegmentBoundary,
    onExit: onExitTimeline,
    onMerge: onMergeSelection,
    onClear: onClearRange,
    onCopy: onCopySelection,
    onRecognize: (span) => recognize.current(span),
    onSplit,
    onCreateAt: (at) => {
      const span = newChunk.spanAt(at);
      if (span && recognize.current(span)) edit.moveTo(span.end);
    },
    page: () => ((scrollRef.current?.clientHeight ?? 0) * 0.9 * rate) / pps,
    playhead: () => (playing ? store.get().playbackPosition : null),
    onProblem: setBoundaryError,
  });
  /** 重ねて出したもの（新しいチャンクなど）を閉じた後の戻り先。 */
  const leavePanel = () => {
    if (mode === "timeline") edit.focusCursor();
    else onExitBoundary();
  };
  const newChunk = useNewChunk({
    document,
    rate,
    blocked: createBlocked,
    recognizing,
    onCreate: onCreateChunk,
    // タイムライン編集では、作ったチャンクがそのまま選ばれる（同じ時刻のものを選び続ける）。
    onCreated: (segmentId) => (mode === "timeline" ? edit.focusCursor() : onJumpToSegment(segmentId)),
    onProblem: setBoundaryError,
  });
  const newChunkKeys = useNewChunkKeys(newChunk, { rate, pps, onExit: leavePanel });
  /** 範囲を選んで、見える所へ出す。`near` なら、文字のある所からは近い所へ。 */
  const openNewChunk = (at: number, near = false) => {
    setBoundaryError(null);
    onEnterBoundary();
    const span = newChunk.open(at, near);
    const el = scrollRef.current;
    if (!span || !el) return;
    const [top, bottom] = [toY(span.start), toY(span.end)];
    if (top < el.scrollTop || bottom > el.scrollTop + el.clientHeight) {
      el.scrollTop = Math.max(0, top - el.clientHeight / 4);
    }
  };
  const queue = useRangeQueue({
    segments,
    total: totalSamples,
    blocked: rangeBlocked,
    busy: recognizing,
    onSend: onRecut,
    onDone: (span, segmentId) => {
      if (segmentId) return onRegistered(segmentId);
      // 文字が出なかった。次の範囲へ進んでいなければ、手で打つ欄を出す（進んでいれば、お知らせだけ）。
      const here = edit.active && edit.atNow() === span.end && !edit.selectionNow().ranged;
      if (here && !playing && queue.waiting.length === 0) newChunk.typeIn(span);
    },
    onProblem: setBoundaryError,
  });
  recognize.current = (span) => {
    if (recognizeBlocked) {
      setBoundaryError(recognizeBlocked);
      return false;
    }
    if (rangeBlocked) {
      setBoundaryError(rangeBlocked);
      return false;
    }
    if (span.end - span.start < shortestChunk(rate)) {
      setBoundaryError(tr("timelineEdit.tooShort", { seconds: shortestChunk(rate) / rate }));
      return false;
    }
    queue.add(span);
    return true;
  };
  /** ドラッグで範囲を引いている（引き始めの時刻）。セグメント編集では Shift を押しながら。 */
  const drawing = useRef<number | null>(null);
  const drawn = useRef(false);
  const extending = useRef(false);
  const drawRange = (from: number, to: number) => {
    if (mode !== "timeline" && !edit.enter(from)) return;
    if (!drawn.current) edit.moveTo(from);
    edit.moveTo(to, true);
  };

  // ---- ドラッグでスクロール（少し動かしてから。動かさずに離したらクリックとして扱う）----
  const drag = useRef<{ id: number; y: number; top: number } | null>(null);
  const dragMoved = useRef(false);
  const [dragging, setDragging] = useState(false);
  const onDragPointerDown = (event: React.PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || event.pointerType === "touch") return;
    if ((event.target as HTMLElement).closest(HANDLES)) return;
    const el = scrollRef.current;
    if (!el) return;
    dragMoved.current = false;
    drag.current = { id: event.pointerId, y: event.clientY, top: el.scrollTop };
    // 本文と同じく、タイムライン編集ではそのままのドラッグで選ぶ（スクロールはホイールで）。
    drawing.current = event.shiftKey || mode === "timeline" ? sampleAt(event.clientY) : null;
    extending.current = event.shiftKey;
    if (event.shiftKey) {
      // 本文の選択を広げない。離した後のクリックでも移らない。
      event.preventDefault();
      el.setPointerCapture(event.pointerId);
      dragMoved.current = true;
    }
  };
  const onDragPointerMove = (event: React.PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    const el = scrollRef.current;
    if (!d || !el || d.id !== event.pointerId) return;
    if (drawing.current !== null) {
      // 少し動かすまではクリック（Shift なら、今のカーソルから広げる）とみなす。
      if (Math.abs(event.clientY - d.y) < DRAG_THRESHOLD && !drawn.current) return;
      if (!drawn.current) {
        dragMoved.current = true;
        el.setPointerCapture(event.pointerId);
      }
      drawRange(drawing.current, sampleAt(event.clientY));
      drawn.current = true;
      return;
    }
    const dy = event.clientY - d.y;
    if (!dragMoved.current) {
      if (Math.abs(dy) < DRAG_THRESHOLD) return;
      dragMoved.current = true;
      setDragging(true);
      el.setPointerCapture(event.pointerId);
    }
    el.scrollTop = d.top - dy;
  };
  const onDragPointerEnd = (event: React.PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d || d.id !== event.pointerId) return;
    drag.current = null;
    setDragging(false);
    if (drawing.current !== null) {
      if (!drawn.current && extending.current && event.type !== "pointercancel") {
        if (mode === "timeline") edit.moveTo(sampleAt(event.clientY), true);
        else edit.enter(sampleAt(event.clientY));
      }
      if (drawn.current || extending.current) edit.focusCursor();
      drawing.current = null;
      drawn.current = false;
    }
    if (scrollRef.current?.hasPointerCapture(event.pointerId)) {
      scrollRef.current.releasePointerCapture(event.pointerId);
    }
    // 動かさなかったときは、この後のクリックをそのまま通す。
    if (!dragMoved.current) return;
    // ポインターキャプチャ中はクリックが出ないこともあるので、次のタスクで戻しておく。
    setTimeout(() => {
      dragMoved.current = false;
    }, 0);
  };

  // 再生中に選び始めた・選び直した範囲は、選び終わる（認識に出す・外す）まで見える所に置いておく。
  const ranged = edit.selection?.ranged ? `${edit.selection.start}-${edit.selection.end}` : null;
  const rangeAtPlay = useRef<string | null>(null);
  const wasPlaying = useRef(false);
  if (playing !== wasPlaying.current) {
    wasPlaying.current = playing;
    rangeAtPlay.current = ranged;
  }
  useFollowPlayback({
    scrollRef,
    store,
    segments,
    rate,
    pps,
    playing,
    target: playingSegmentId,
    held: () =>
      drag.current !== null ||
      edgeRef.current !== null ||
      edit.grip !== null ||
      newChunk.draft !== null ||
      menu !== null ||
      (ranged !== null && ranged !== rangeAtPlay.current),
  });

  /** 画面の y（px）の時刻。 */
  const sampleAt = (clientY: number) => {
    const el = scrollRef.current;
    return el
      ? samplesAtY(clientY - el.getBoundingClientRect().top + el.scrollTop, rate, pps)
      : 0;
  };
  /** 右クリックのメニュー（押した時刻で前後を切り取る）。 */
  const [menu, setMenu] = useState<{ x: number; y: number; at: number } | null>(null);
  const trimAt = (edge: TrimEdge, at: number) => {
    const span = document && movedSpan(document, edge, at);
    if (span) onTrim(trimTarget(document, span));
  };

  // Space+↑↓（終わり）・Shift+Space+↑↓（始まり）: 押している間は仮に動かし、Space を離したら決める。
  // キーは描き直しより速く続くことがあるので、今の値は ref に持つ。
  const edgeRef = useRef<EdgeDraft | null>(null);
  const [edgeDraft, setEdgeDraft] = useState<EdgeDraft | null>(null);
  const showEdge = (next: EdgeDraft | null) => {
    edgeRef.current = next;
    setEdgeDraft(next);
  };
  const nudgeChunkEdge = (edge: ChunkEdge, direction: -1 | 1, repeat: boolean) => {
    if (readOnly) return setBoundaryError(tr("common.isReadOnly"));
    let current = edgeRef.current;
    if (current && current.edge !== edge) {
      void commitChunkEdge();
      current = null;
    }
    if (!current) {
      const active = segments.find((s) => s.id === activeSegmentId);
      const at = edit.active ? edit.atNow() : (caretTime.get() ?? active?.start ?? 0);
      const index = chunkIndexAt(chunks, at);
      const range = chunkEdgeRange(chunks, segments, index, edge, rate, totalSamples);
      if (!range) return setBoundaryError(tr("timeline.nudgeChunkEdgeSetBoundaryError"));
      current = { ...range, to: range.at };
    }
    repeats.current = repeat ? repeats.current + 1 : 0;
    const [min, max] = current.limits;
    const to = current.to + direction * chunkEdgeStep(rate, repeats.current);
    setBoundaryError(null);
    showEdge({ ...current, to: Math.min(max, Math.max(min, to)) });
    reveal(to, to);
  };
  const commitChunkEdge = async () => {
    const moved = edgeRef.current;
    if (!moved) return;
    edgeRef.current = null;
    const problem =
      moved.to === moved.at ? null : await onMoveBoundary(moved.chunkId, moved.edge, moved.to);
    if (problem) setBoundaryError(problem);
    // 結果を待つ間に次の端を動かし始めていたら、その表示を残す。
    if (!edgeRef.current) setEdgeDraft(null);
  };
  // 動かせなかった理由は、しばらくしたら消す。
  useEffect(() => {
    if (!boundaryError) return;
    const timer = window.setTimeout(() => setBoundaryError(null), 5000);
    return () => window.clearTimeout(timer);
  }, [boundaryError]);

  if (apiRef) {
    apiRef.current = {
      enter: () => {
        edit.enter(startAt());
      },
      exit: edit.exit,
      focusNearestBoundary: () => edit.holdNearest(startAt()),
      cursor: () => (mode === "timeline" ? edit.atNow() : null),
      step: edit.step,
      selection: () => (mode === "timeline" ? edit.selectionNow() : null),
      focusCursor: edit.focusCursor,
      recognize: (span) => {
        if (recognize.current(span)) edit.moveTo(span.end);
      },
      takeBack: () => {
        const back = queue.takeBack();
        if (!back) return null;
        edit.select(back.span);
        return back.running ? "running" : "waiting";
      },
      openNewChunk: () => {
        if (edit.active) return openNewChunk(edit.atNow(), true);
        const active = segments.find((s) => s.id === activeSegmentId);
        openNewChunk(caretTime.get() ?? active?.end ?? store.get().playbackPosition, true);
      },
      nudgeChunkEdge,
      zoomBy: (step) =>
        zoomRef.current(step === 0 ? TIMELINE_DEFAULT_ZOOM : currentZoom.current + step),
      commitChunkEdge: () => void commitChunkEdge(),
      cancelChunkEdge: () => showEdge(null),
    };
  }

  // 本文に合わせて大きく飛ぶこともあるので、表示範囲の高さ分は前後に余分に描いておく。
  const overscan = Math.max(OVERSCAN, view.height);
  const fromSample = Math.max(0, ((view.top - overscan - PAD) / pps) * rate);
  const toSample = ((view.top + view.height + overscan - PAD) / pps) * rate;
  const [first, last] = visibleRange(segments, fromSample, toSample);
  // 目盛りは数字と短い印だけ（整数の刻みで数えて誤差をためない）。
  const step = tickStepSeconds(pps);
  const ticks: number[] = [];
  const endSec = Math.min(toSample, totalSamples) / rate;
  // 録音時刻では、切りのよい時刻に目盛りが来るように、始まりの分だけずらす。
  const origin = clock ? startClock : null;
  const shift = origin ?? 0;
  const firstTick = Math.max(Math.ceil(shift / step), Math.floor((fromSample / rate + shift) / step));
  for (let i = firstTick; i * step - shift <= endSec; i += 1) ticks.push(i * step);
  const tickText = (at: number) => (origin === null ? formatTick(at, step) : formatClockTick(at, step));
  /** 帯・右クリックに出す時刻（表示に合わせる）。 */
  const timeText = (samples: number) =>
    origin === null ? formatShort(samples, rate) : formatClockTick(origin + samples / rate, 1);
  const needsStart = clock && origin === null && Boolean(document?.audio);
  // 狭いウィンドウでは帯の幅だけにする（境界を動かしているあいだは広げる）。
  const compact =
    narrow && mode !== "timeline" && edgeDraft === null && newChunk.draft === null;
  // 時刻の数字の幅（最も長い目盛りの文字数から）。帯は数字のすぐ右に置く。
  const labelWidth = tickText(totalSamples / rate).length * 6 + 8;
  const width = labelWidth + BAND_AREA;

  return (
    <aside
      className={[styles.timeline, compact ? styles.compact : "", mode === "timeline" ? styles.editing : ""].filter(Boolean).join(" ")}
      style={{ "--tl-w": `${width}px`, "--tl-label": `${labelWidth}px` } as React.CSSProperties}
      aria-label={tr("timeline.label")}
      data-focus-hide
    >
      <div className={styles.head}>
        <div className={styles.zoom}>
          <IconButton
            icon={Minus}
            label={zoomOutHint}
            tip={SHORTCUT_NOTES.zoomOut}
            size={14}
            className={styles.zoomButton}
            disabled={zoom <= 0}
            onClick={() => zoomTo(zoom - 1)}
          />
          <IconButton
            icon={Plus}
            label={zoomInHint}
            tip={SHORTCUT_NOTES.zoomIn}
            size={14}
            className={styles.zoomButton}
            disabled={zoom >= TIMELINE_ZOOM_PX_PER_SEC.length - 1}
            onClick={() => zoomTo(zoom + 1)}
          />
        </div>
        {needsStart && !compact && (
          <button
            type="button"
            className={styles.needsStart}
            disabled={!onSetStart}
            title={tr("timeline.buttonTitle")}
            onClick={onSetStart}
          >
            {tr("timeline.text")}
          </button>
        )}
      </div>
      <div
        ref={scrollRef}
        className={[styles.scroll, dragging ? styles.dragging : ""].filter(Boolean).join(" ")}
        onPointerDown={onDragPointerDown}
        onPointerMove={onDragPointerMove}
        onPointerUp={onDragPointerEnd}
        onPointerCancel={onDragPointerEnd}
        onContextMenu={(event) => {
          event.preventDefault();
          if (!document?.audio) return;
          setMenu({ x: event.clientX, y: event.clientY, at: sampleAt(event.clientY) });
        }}
        onClickCapture={(event) => {
          // ドラッグでスクロールした直後のクリックは、ジャンプにしない。
          if (dragMoved.current) {
            dragMoved.current = false;
            event.stopPropagation();
            event.preventDefault();
          }
        }}
      >
        <div
          className={styles.track}
          style={{ height }}
          onClickCapture={(event) => {
            // タイムライン編集では、押した所へカーソルを移す（本文へは移らない）。
            if (mode !== "timeline" || (event.target as HTMLElement).closest(HANDLES)) return;
            event.stopPropagation();
            const at = Math.min(totalSamples, sampleAt(event.clientY));
            edit.moveTo(at);
            edit.focusCursor();
            if (!playing) onSeek(at);
          }}
          onDoubleClick={(event) => {
            if ((event.target as HTMLElement).closest(HANDLES)) return;
            // 本文の語と同じく、2 回押したらその 1 つ（チャンク・文字の無い所）を選ぶ。
            const at = sampleAt(event.clientY);
            if (mode === "timeline" || edit.enter(at)) edit.selectAt(at);
            edit.focusCursor();
          }}
          onClick={(event) => {
            if (event.target !== event.currentTarget) return;
            const samples = Math.min(totalSamples, sampleAt(event.clientY));
            // その時刻の発話（あいだなら次の発話）へ本文を移し、再生位置もそこへ。
            const hit = segmentAtTime(segments, samples);
            if (hit) onJump(segments[hit.index]!.id, samples);
            else onSeek(samples);
          }}
        >
          {!compact &&
            ticks.map((t) => (
              <div
                key={t}
                className={styles.tick}
                style={{ top: toY((t - shift) * rate) }}
                aria-hidden="true"
              >
                <span className={styles.tickLabel}>{tickText(t)}</span>
              </div>
            ))}
          <Bands
            segments={segments}
            first={first}
            last={last}
            pps={pps}
            rate={rate}
            colors={colors}
            names={names}
            activeSegmentId={activeSegmentId}
            selectedSegments={selectedSegments}
            lanes={lanes}
            origin={origin}
            onJump={onJump}
          />
          {edgeDraft && (
            <>
              <div className={styles.edgeLine} style={{ top: toY(edgeDraft.to) }} aria-hidden="true" />
              <span className={styles.draftTime} style={{ top: toY(edgeDraft.to) }}>
                {formatPrecise(edgeDraft.to, rate)}
                <br />
                {formatDelta(edgeDraft.to - edgeDraft.at, rate)}
              </span>
            </>
          )}
          {document?.audio && !compact && (
            <TimelineTrim
              document={document}
              pps={pps}
              toY={toY}
              sampleAt={sampleAt}
              blocked={trimBlocked}
              onTrim={onTrim}
              onExit={leavePanel}
            />
          )}
          <NewChunkRange
            control={newChunk}
            rate={rate}
            toY={toY}
            sampleAt={sampleAt}
            onKeyDown={newChunkKeys}
          />
          {/* 編集する位置を示す線は 1 本だけ。セグメント編集では本文のカーソル、タイムライン編集では選んだ所。 */}
          {mode === "segment" && <CaretLine store={caretTime} toY={toY} rate={rate} />}
          {[...(queue.running && !queue.running.accepted ? [queue.running] : []), ...queue.waiting].map((span) => (
            <div
              key={`${span.start}-${span.end}`}
              className={editStyles.waiting}
              style={{ top: toY(span.start), height: Math.max(2, toY(span.end) - toY(span.start)) }}
              data-timeline-waiting=""
              aria-hidden="true"
            />
          ))}
          <TimelineCursor control={edit} rate={rate} total={totalSamples} toY={toY} sampleAt={sampleAt} />
          <Playhead store={store} toY={toY} />
        </div>
      </div>
      {menu && (
        <CaretMenu
          x={menu.x}
          y={menu.y}
          label={trimBlocked ?? tr("timeline.label4", { timeText: timeText(menu.at) })}
          onClose={() => setMenu(null)}
        >
          <MenuItems
            close={() => setMenu(null)}
            items={[
              {
                key: "new-chunk",
                label: tr("timelineNewChunk.menuLabel"),
                note: createBlocked
                  ? undefined
                  : newChunk.canCreateAt(menu.at)
                    ? tr("timelineNewChunk.menuNote")
                    : tr("timelineNewChunk.notEmpty"),
                disabled: createBlocked !== null || !newChunk.canCreateAt(menu.at),
                onSelect: () => openNewChunk(menu.at),
              },
              {
                key: "before",
                divided: true,
                label: tr("timeline.beforeLabel"),
                note: tr("timeline.beforeNote"),
                disabled: trimBlocked !== null,
                onSelect: () => trimAt("start", menu.at),
              },
              {
                key: "after",
                label: tr("timeline.afterLabel"),
                note: tr("timeline.beforeNote"),
                disabled: trimBlocked !== null,
                onSelect: () => trimAt("end", menu.at),
              },
              {
                key: "cancel",
                label: tr("timeline.cancelLabel"),
                disabled: trimBlocked !== null || !document?.trim,
                onSelect: () => onTrim(null),
              },
              ...(onToggleClock
                ? [
                    {
                      key: "clock",
                      label: clock ? tr("timeline.clockLabel") : tr("timeline.clockLabel2"),
                      note: startClock === null ? tr("timeline.clockNote") : undefined,
                      divided: true,
                      onSelect: onToggleClock,
                    },
                  ]
                : []),
            ]}
          />
        </CaretMenu>
      )}
      {newChunk.draft && (
        <NewChunkPanel
          control={newChunk}
          rate={rate}
          recognizeBlocked={recognizeBlocked}
          onKeyDown={newChunkKeys}
          onExit={leavePanel}
        />
      )}
      {edgeDraft && (
        <div className={styles.guide} role="status" aria-live="polite">
          <p className={styles.guideHead}>
            <span className={styles.guideChunk}>
              {tr("timeline.text3", { value: edgeDraft.edge === "start" ? tr("timeline.text2") : tr("common.exit") })}
            </span>
            <span className={styles.guideTime}>{formatPrecise(edgeDraft.to, rate)}</span>
            <span className={styles.guideDelta}>{formatDelta(edgeDraft.to - edgeDraft.at, rate)}</span>
          </p>
          <dl className={styles.guideKeys}>
            <GuideKeys
              actions={
                edgeDraft.edge === "start"
                  ? ["chunkStartEarlier", "chunkStartLater"]
                  : ["chunkEndEarlier", "chunkEndLater"]
              }
              text={tr("timeline.text4", { ms: CHUNK_EDGE_MS })}
            />
            <dt>{tr("timeline.text5")}</dt>
            <dd>{tr("timeline.text6")}</dd>
            <dt>Esc</dt>
            <dd>{tr("common.quit")}</dd>
          </dl>
        </div>
      )}
      {!edgeDraft && !newChunk.draft && (boundaryError || edit.active) && (
        <div className={styles.guide} role="status" aria-live="polite">
          {boundaryError && <p className={styles.guideError}>{boundaryError}</p>}
          <TimelineEditGuide
            control={edit}
            rate={rate}
            playing={playing}
            queue={{ running: queue.running !== null, waiting: queue.waiting.length }}
          />
        </div>
      )}
    </aside>
  );
}

const Bands = memo(function Bands({
  segments,
  first,
  last,
  pps,
  rate,
  colors,
  names,
  activeSegmentId,
  selectedSegments,
  lanes,
  origin,
  onJump,
}: {
  segments: DocumentView["segments"];
  first: number;
  last: number;
  pps: number;
  rate: number;
  colors: ReadonlyMap<string, number>;
  names: ReadonlyMap<string, string>;
  activeSegmentId: string | null;
  selectedSegments: ReadonlySet<string>;
  lanes: ReadonlyMap<string, 0 | 1>;
  /** 録音時刻で出すときの、録音を始めた時刻（秒）。 */
  origin: number | null;
  onJump: (segmentId: string, start: number) => void;
}) {
  const timeText = (samples: number) =>
    origin === null ? formatShort(samples, rate) : formatClockTick(origin + samples / rate, 1);
  return (
    <>
      {segments.slice(first, last).map((segment) => {
        const top = timelineY(segment.start, rate, pps);
        const bandHeight = Math.max(2, ((segment.end - segment.start) / rate) * pps - 1);
        const classes = [
          styles.band,
          segment.id === activeSegmentId ? styles.active : "",
          selectedSegments.has(segment.id) ? styles.selected : "",
          segment.locked ? styles.locked : "",
          lanes.has(segment.id) ? styles.half : "",
          lanes.get(segment.id) === 1 ? styles.second : "",
        ]
          .filter(Boolean)
          .join(" ");
        return (
          <button
            key={segment.id}
            type="button"
            tabIndex={-1}
            className={classes}
            data-band={segment.id}
            style={
              {
                top,
                height: bandHeight,
                "--band-color": bandColor(segment, colors),
              } as CSSProperties
            }
            aria-label={`${primarySpeakerLabel(segment, names)} ${timeText(segment.start)}〜${timeText(segment.end)}`}
            title={[
              `${primarySpeakerLabel(segment, names)} ${timeText(segment.start)}〜${timeText(segment.end)}`,
              segment.heading
                ? headingLine(segment.heading, segment.note)
                : segment.note
                  ? `※${segment.note}`
                  : "",
            ]
              .filter(Boolean)
              .join("\n")}
            onClick={() => onJump(segment.id, segment.start)}
          >
            {(segment.heading || segment.note) && (
              <span
                className={segment.heading ? styles.headingMark : styles.noteMark}
                aria-hidden="true"
              >
                {segment.heading ? "■" : "※"}
              </span>
            )}
          </button>
        );
      })}
    </>
  );
});

/** カーソル直後の文字が鳴り始める位置の横線。 */
function CaretLine({
  store,
  toY,
  rate,
}: {
  store: CaretTimeStore;
  toY: (samples: number) => number;
  rate: number;
}) {
  const position = useCaretPosition(store);
  if (position === null) return null;
  return (
    <div
      className={styles.caretLine}
      style={{ top: toY(position) }}
      data-caret-line={formatPrecise(position, rate)}
      aria-hidden="true"
    />
  );
}

/** 再生位置の横線。 */
function Playhead({
  store,
  toY,
}: {
  store: StreamStore;
  toY: (samples: number) => number;
}) {
  const position = useStreamValue(store, (v) => v.playbackPosition);
  return (
    <div className={styles.playhead} style={{ top: toY(position) }} aria-hidden="true" />
  );
}

/** タイムラインを帯の幅だけにするウィンドウ幅（これより狭いとき）。 */
export const TIMELINE_COMPACT_BELOW_PX = 960;

/** ウィンドウが狭いか（幅を変えると追従する）。 */
function useNarrowWindow(): boolean {
  const query = `(max-width: ${TIMELINE_COMPACT_BELOW_PX - 1}px)`;
  const [narrow, setNarrow] = useState(
    () => typeof window !== "undefined" && window.matchMedia?.(query).matches === true,
  );
  useEffect(() => {
    const media = window.matchMedia?.(query);
    if (!media) return;
    const update = () => setNarrow(media.matches);
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, [query]);
  return narrow;
}
