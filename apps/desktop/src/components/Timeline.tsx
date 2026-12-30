import type {
  ChunkEdge,
  DocumentView,
  RecognitionLock,
  SampleSpan,
} from "@desktop-asr/contract";
import { Minus, Plus } from "lucide-react";
import {
  useContext,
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
  adjacentBoundary,
  boundaryKeyAction,
  fineBoundaryStep,
  anchoredScroll,
  nudgeBoundary,
  bandColor,
  boundaryLockedBy,
  chunkEdgeRange,
  chunkEdgeStep,
  chunkIndexAt,
  type ChunkEdgeRange,
  formatDelta,
  formatPrecise,
  nearestBoundary,
  samplesAtY,
  timelineBoundaryStep,
  type TimelineBoundary,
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
  timelineBoundaries,
  timelineY,
  segmentAtTime,
  visibleRange,
} from "../app/timelineView.ts";
import { headingLine } from "../app/transcriptExport.ts";
import type { ShortcutAction } from "../app/keyboardShortcuts.ts";
import { ShortcutBindingsContext, useShortcutHint } from "../app/shortcutHints.tsx";
import { type StreamStore, useStreamValue } from "../app/useStreamVisuals.ts";
import { CaretMenu } from "./CaretMenu.tsx";
import { IconButton } from "./IconButton.tsx";
import { MenuItems } from "./PopoverButton.tsx";
import { NewChunkPanel, NewChunkRange, useNewChunk, useNewChunkKeys } from "./TimelineNewChunk.tsx";
import { TimelineTrim } from "./TimelineTrim.tsx";
import styles from "./Timeline.module.css";
import { BOUNDARY_FINE_MS, CHUNK_EDGE_MS } from "../app/limits.ts";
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
  /** 境界から本文へ戻る（Esc）。 */
  onExitBoundary: () => void;
  /** 本文から境界へ移る直前。 */
  onEnterBoundary: () => void;
  apiRef?: RefObject<TimelineApi | null>;
}

/** 外から呼ぶ操作（ショートカット）。 */
export interface TimelineApi {
  focusNearestBoundary: () => void;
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

interface BoundaryDraft {
  key: string;
  to: number;
  original: number;
}
/** 表示範囲の外にも描いておく高さ（px）。 */
const OVERSCAN = 400;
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
  onExitBoundary,
  onEnterBoundary,
  apiRef,
}: TimelineProps) {
  const bindings = useContext(ShortcutBindingsContext);
  const boundaryKeys = [...bindings.boundaryEarlier, ...bindings.boundaryLater].join(" ");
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

  // ---- 境界の修正（段階 6。発話境界は W1-3）----
  const chunks = document?.chunks ?? [];
  const boundaries = useMemo(
    () => timelineBoundaries(chunks, segments),
    [chunks, segments],
  );
  // 描いている境界ごとに引くので、長い文書でも全件を探さないように表にしておく。
  const boundaryByKey = useMemo(
    () => new Map(boundaries.map((b) => [b.key, b] as const)),
    [boundaries],
  );
  const boundaryOf = (key: string) => boundaryByKey.get(key);
  const [draft, setDraft] = useState<BoundaryDraft | null>(null);
  const [focused, setFocused] = useState<string | null>(null);
  const narrow = useNarrowWindow();
  const [boundaryError, setBoundaryError] = useState<string | null>(null);
  const handleRefs = useRef(new Map<string, HTMLButtonElement>());
  const pendingFocus = useRef<string | null>(null);
  const repeats = useRef(0);
  const margin = Math.round(rate * 0.1);

  const lockReason = (key: string) => {
    const boundary = boundaryOf(key);
    if (readOnly) return tr("common.isReadOnly");
    if (!boundary) return tr("timeline.lockReason");
    return boundaryLockedBy(boundary, recognitionLocks)
      ? tr("timeline.lockReason2")
      : null;
  };

  const focusBoundary = (key: string) => {
    const boundary = boundaryOf(key);
    const el = scrollRef.current;
    if (!boundary) return;
    if (focused === null) onEnterBoundary();
    setFocused(key);
    pendingFocus.current = key;
    if (el) {
      const y = toY(boundary.at);
      if (y < el.scrollTop + 16 || y > el.scrollTop + el.clientHeight - 16) {
        el.scrollTop = Math.max(0, y - el.clientHeight / 2);
      }
    }
    handleRefs.current.get(key)?.focus({ preventScroll: true });
  };
  // 表示範囲の外の境界は、スクロールして描かれてからフォーカスする。
  useEffect(() => {
    const id = pendingFocus.current;
    if (!id) return;
    const el = handleRefs.current.get(id);
    if (!el) return;
    pendingFocus.current = null;
    if (window.document.activeElement !== el) el.focus({ preventScroll: true });
  });

  const cancelDraft = () => {
    setDraft(null);
    setBoundaryError(null);
  };

  const commitDraft = async () => {
    if (!draft) return;
    const boundary = boundaryOf(draft.key);
    if (!boundary || draft.to === draft.original) {
      cancelDraft();
      return;
    }
    setBoundaryError(null);
    const problem =
      boundary.kind === "chunk"
        ? await onMoveBoundary(boundary.id, "end", draft.to)
        : await onMoveSegmentBoundary(boundary.id, draft.to);
    if (problem) setBoundaryError(problem);
    else setDraft(null);
  };

  const startDraft = (key: string): BoundaryDraft | null => {
    const reason = lockReason(key);
    if (reason) {
      setBoundaryError(reason);
      return null;
    }
    if (draft?.key === key) return draft;
    const boundary = boundaryOf(key);
    if (!boundary) return null;
    return { key, to: boundary.at, original: boundary.at };
  };

  const onBoundaryKeyDown = (
    event: React.KeyboardEvent<HTMLButtonElement>,
    key: string,
  ) => {
    const action = boundaryKeyAction(event.nativeEvent, bindings);
    if (!action) return;
    event.preventDefault();
    event.stopPropagation();
    switch (action.type) {
      case "go": {
        const id = adjacentBoundary(
          boundaries,
          key,
          0,
          action.direction,
          action.chunkOnly ? "chunk" : undefined,
        );
        if (!id || id === key) return;
        if (draft && draft.key !== id) cancelDraft();
        focusBoundary(id);
        return;
      }
      case "move": {
        const base = startDraft(key);
        const boundary = boundaryOf(key);
        if (!base || !boundary) return;
        repeats.current = event.repeat ? repeats.current + 1 : 0;
        const step = action.fine
          ? fineBoundaryStep(rate)
          : timelineBoundaryStep(rate, pps, repeats.current);
        setBoundaryError(null);
        setDraft({
          ...base,
          to: nudgeBoundary(boundary, base.to, action.direction * step, margin),
        });
        return;
      }
      case "commit":
        // 押し続けても、結果を待つ間に同じ移動を重ねて送らない。
        if (!event.repeat) void commitDraft();
        return;
      case "cancel":
        if (draft || boundaryError) cancelDraft();
        else onExitBoundary();
    }
  };

  // ---- 文字の無い所に新しいチャンクを作る ----
  const newChunk = useNewChunk({
    document,
    rate,
    blocked: createBlocked,
    recognizing,
    onCreate: onCreateChunk,
    onCreated: onJumpToSegment,
    onProblem: setBoundaryError,
  });
  const newChunkKeys = useNewChunkKeys(newChunk, { rate, pps, onExit: onExitBoundary });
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
  /** Shift を押しながらのドラッグで範囲を引いている（引き始めの時刻）。 */
  const drawing = useRef<number | null>(null);

  // ---- ドラッグでスクロール（少し動かしてから。動かさずに離したらクリックとして扱う）----
  const drag = useRef<{ id: number; y: number; top: number } | null>(null);
  const dragMoved = useRef(false);
  const [dragging, setDragging] = useState(false);
  const onDragPointerDown = (event: React.PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || event.pointerType === "touch") return;
    if ((event.target as HTMLElement).closest("[data-boundary-id], [data-trim-edge], [data-new-chunk-edge]")) return;
    const el = scrollRef.current;
    if (!el) return;
    dragMoved.current = false;
    drag.current = { id: event.pointerId, y: event.clientY, top: el.scrollTop };
    drawing.current = event.shiftKey ? sampleAt(event.clientY) : null;
    if (event.shiftKey) {
      // 本文の選択を広げない。離した後のクリックでも移らない。
      event.preventDefault();
      onEnterBoundary();
      setBoundaryError(null);
      el.setPointerCapture(event.pointerId);
      dragMoved.current = true;
    }
  };
  const onDragPointerMove = (event: React.PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    const el = scrollRef.current;
    if (!d || !el || d.id !== event.pointerId) return;
    if (drawing.current !== null) {
      newChunk.drag(drawing.current, sampleAt(event.clientY), false);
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
      if (event.type === "pointercancel") newChunk.cancel();
      else newChunk.drag(drawing.current, sampleAt(event.clientY), true);
      drawing.current = null;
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

  const onBoundaryMouseDown = (
    event: React.MouseEvent<HTMLButtonElement>,
    key: string,
  ) => {
    // 右クリックはメニューに使う。
    if (event.button !== 0) return;
    event.preventDefault();
    event.stopPropagation();
    focusBoundary(key);
    const base = startDraft(key);
    const boundary = boundaryOf(key);
    const el = scrollRef.current;
    if (!base || !boundary || !el) return;
    setBoundaryError(null);
    setDraft(base);
    const move = (e: globalThis.MouseEvent) => {
      setDraft({ ...base, to: nudgeBoundary(boundary, sampleAt(e.clientY), 0, margin) });
    };
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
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
      const index = chunkIndexAt(chunks, caretTime.get() ?? active?.start ?? 0);
      const range = chunkEdgeRange(chunks, segments, index, edge, rate, totalSamples);
      if (!range) return setBoundaryError(tr("timeline.nudgeChunkEdgeSetBoundaryError"));
      current = { ...range, to: range.at };
    }
    repeats.current = repeat ? repeats.current + 1 : 0;
    const [min, max] = current.limits;
    const to = current.to + direction * chunkEdgeStep(rate, repeats.current);
    setBoundaryError(null);
    showEdge({ ...current, to: Math.min(max, Math.max(min, to)) });
    const el = scrollRef.current;
    const y = toY(to);
    if (el && (y < el.scrollTop + 24 || y > el.scrollTop + el.clientHeight - 24)) {
      el.scrollTop = Math.max(0, y - el.clientHeight / 2);
    }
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
  // 動かせなかった理由は、しばらくしたら消す（境界を選んでいる間は残す）。
  useEffect(() => {
    if (!boundaryError || focused) return;
    const timer = window.setTimeout(() => setBoundaryError(null), 5000);
    return () => window.clearTimeout(timer);
  }, [boundaryError, focused]);

  // Alt+B（ショートカットから呼ぶ）: 今の発話（無ければ再生位置）にいちばん近い境界へ。
  // チャンク境界を優先する（無ければ発話境界）。←→ で発話境界にも移れる。
  const focusNearest = () => {
    const active = segments.find((s) => s.id === activeSegmentId);
    const id = nearestBoundary(
      boundaries,
      active ? active.end : store.get().playbackPosition,
      "chunk",
    );
    if (id) focusBoundary(id);
    else setBoundaryError(tr("timeline.focusNearestSetBoundaryError"));
  };
  if (apiRef) {
    apiRef.current = {
      focusNearestBoundary: focusNearest,
      openNewChunk: () => {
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
    narrow && focused === null && draft === null && edgeDraft === null && newChunk.draft === null;
  // 時刻の数字の幅（最も長い目盛りの文字数から）。帯は数字のすぐ右に置く。
  const labelWidth = tickText(totalSamples / rate).length * 6 + 8;
  const width = labelWidth + BAND_AREA;
  const focusedBoundary = focused ? (boundaryOf(focused) ?? null) : null;

  return (
    <aside
      className={[styles.timeline, compact ? styles.compact : ""].filter(Boolean).join(" ")}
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
          onClick={(event) => {
            if (event.target !== event.currentTarget) return;
            const rect = event.currentTarget.getBoundingClientRect();
            const y = event.clientY - rect.top - PAD;
            const samples = Math.max(0, Math.min(totalSamples, (y / pps) * rate));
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
          {boundaries.map((boundary) => {
            const { key } = boundary;
            const isDraft = draft?.key === key;
            const at = isDraft ? draft.to : boundary.at;
            if (!isDraft && focused !== key && (at < fromSample || at > toSample)) {
              return null;
            }
            const reason = lockReason(key);
            const label = boundary.kind === "chunk" ? tr("timeline.label2") : tr("timeline.label3");
            return (
              <button
                key={key}
                ref={(el) => {
                  if (el) handleRefs.current.set(key, el);
                  else handleRefs.current.delete(key);
                }}
                type="button"
                data-boundary-id={key}
                className={[
                  styles.boundary,
                  boundary.kind === "segment" ? styles.segmentBoundary : "",
                  focused === key ? styles.boundaryFocused : "",
                  isDraft ? styles.boundaryDraft : "",
                  reason ? styles.boundaryLocked : "",
                ]
                  .filter(Boolean)
                  .join(" ")}
                style={{ top: toY(at) }}
                tabIndex={focused === key ? 0 : -1}
                title={
                  reason ??
                  tr("timeline.buttonTitle3", { label, precise: formatPrecise(at, rate), value: boundaryKeys && tr("timeline.buttonTitle2", { boundaryKeys }), boundaryCommit: bindings.boundaryCommit[0] ? tr("timeline.buttonTitleCommit", { key: bindings.boundaryCommit[0] }) : "" })
                }
                aria-label={`${label} ${formatPrecise(at, rate)}`}
                onFocus={() => setFocused(key)}
                onBlur={(event) => {
                  const next = event.relatedTarget as HTMLElement | null;
                  if (!next?.dataset.boundaryId) setFocused(null);
                }}
                onMouseDown={(event) => onBoundaryMouseDown(event, key)}
                onClick={(event) => event.stopPropagation()}
                onKeyDown={(event) => onBoundaryKeyDown(event, key)}
              />
            );
          })}
          {draft && (
            <span
              className={styles.draftTime}
              style={{ top: toY(draft.to) }}
              aria-live="polite"
            >
              {formatPrecise(draft.to, rate)}
              <br />
              {formatDelta(draft.to - draft.original, rate)}
            </span>
          )}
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
              onExit={onExitBoundary}
            />
          )}
          <NewChunkRange
            control={newChunk}
            rate={rate}
            toY={toY}
            sampleAt={sampleAt}
            onKeyDown={newChunkKeys}
          />
          <CaretLine store={caretTime} toY={toY} rate={rate} />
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
          onExit={onExitBoundary}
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
      {!edgeDraft && !newChunk.draft && (boundaryError || focusedBoundary) && (
        <BoundaryGuide
          boundary={focusedBoundary}
          draft={draft?.key === focusedBoundary?.key ? draft : null}
          error={boundaryError}
          locked={focusedBoundary ? lockReason(focusedBoundary.key) : null}
          rate={rate}
        />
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

/** 再生位置の横線。画面は動かさない（見たい所は利用者が動かす）。 */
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

/** 案内の 1 行。キーは今の割り当てを出す（割り当てが無い操作は行ごと出さない）。 */
function GuideKeys({ actions, text }: { actions: readonly ShortcutAction[]; text: string }) {
  const bindings = useContext(ShortcutBindingsContext);
  const keys = actions.flatMap((action) => bindings[action][0] ?? []);
  if (keys.length === 0) return null;
  return (
    <>
      <dt>{keys.join(" ")}</dt>
      <dd>{text}</dd>
    </>
  );
}

/**
 * 境界を選んでいるあいだの案内（本文の上に重ねる）。どの境界か・動かした量・使えるキーを示す。
 */
function BoundaryGuide({
  boundary,
  draft,
  error,
  locked,
  rate,
}: {
  boundary: TimelineBoundary | null;
  draft: BoundaryDraft | null;
  error: string | null;
  locked: string | null;
  rate: number;
}) {
  const chunk = boundary?.kind !== "segment";
  return (
    <div className={styles.guide} role="status" aria-live="polite">
      {boundary && (
        <p className={styles.guideHead}>
          <span className={chunk ? styles.guideChunk : styles.guideSegment}>
            {chunk ? tr("timeline.label2") : tr("timeline.label3")}
          </span>
          <span className={styles.guideTime}>
            {formatPrecise(draft ? draft.to : boundary.at, rate)}
          </span>
          {draft && draft.to !== draft.original && (
            <span className={styles.guideDelta}>
              {formatDelta(draft.to - draft.original, rate)}
            </span>
          )}
        </p>
      )}
      {(error ?? locked) && <p className={styles.guideError}>{error ?? locked}</p>}
      {boundary && !locked && (
        <dl className={styles.guideKeys}>
          <GuideKeys actions={["boundaryEarlier", "boundaryLater"]} text={tr("timeline.boundaryGuideText")} />
          <GuideKeys
            actions={["boundaryEarlierFine", "boundaryLaterFine"]}
            text={tr("timeline.boundaryGuideFine", { ms: BOUNDARY_FINE_MS })}
          />
          <GuideKeys actions={["boundaryPrev", "boundaryNext"]} text={tr("timeline.boundaryGuideText2")} />
          <GuideKeys
            actions={["boundaryPrevChunk", "boundaryNextChunk"]}
            text={tr("timeline.boundaryGuideChunk")}
          />
          <GuideKeys
            actions={["boundaryCommit"]}
            text={chunk ? tr("timeline.boundaryGuideText3") : tr("timeline.boundaryGuideText4")}
          />
          <dt>Esc</dt>
          <dd>{draft ? tr("timeline.boundaryGuideText5") : tr("timeline.boundaryGuideText6")}</dd>
        </dl>
      )}
    </div>
  );
}
