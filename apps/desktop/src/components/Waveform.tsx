import { loadWaveformPrefs, saveWaveformPrefs } from "../app/waveformPrefs.ts";
import type {
  Command,
  CommandResult,
  DocumentView,
  RecognitionLock,
  WaveformLane,
  WaveformView,
} from "@desktop-asr/contract";
import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type UIEvent,
} from "react";
import {
  Link2,
  Link2Off,
  Minus,
  PanelRightClose,
  Plus,
  RotateCcw,
} from "lucide-react";
import { formatShort } from "../app/format.ts";
import type { WaveformSyncMode } from "../app/waveformSync.ts";
import {
  adjacentBoundary,
  anchoredScrollTop,
  boundaryStepSamples,
  clampWaveformZoom,
  nudgeBoundary,
  isCurrentWaveformPeakResponse,
  nudgeWaveformRange,
  recognitionWindowPreview,
  segmentHighlights,
  selectionStepSamples,
  waveformLaneHeight,
  type RecognitionPreview,
} from "../app/waveformView.ts";
import { IconButton } from "./IconButton.tsx";
import { useShortcutHint } from "../app/shortcutHints.tsx";
import styles from "./Waveform.module.css";

export interface WaveformProps {
  document: DocumentView | null;
  waveform: WaveformView | null;
  peaks: WaveformLane[];
  peaksRequestId: number | null;
  playbackPosition: number;
  capturedUntil: number;
  persistedUntil: number;
  recording: boolean;
  syncMode: WaveformSyncMode;
  onUserScroll: () => void;
  onResync: () => void;
  onCollapse?: () => void;
  onCommand: (command: Command) => Promise<CommandResult>;
  selectedChunkIds?: ReadonlySet<string>;
  onSelectChunk?: (chunkId: string, event: MouseEvent) => void;
  /** 本文でキャレットがある発話。無ければ再生位置の発話を濃くする。 */
  activeSegmentId?: string | null;
  /** 読み取り専用（境界を動かさない）。 */
  readOnly?: boolean;
  /** 再認識中の前・指定・後。範囲の下書きが無いとき波形に出す。 */
  recognitionLocks?: RecognitionLock[];
}

function formatSample(samples: number, rate: number): string {
  const total = Math.max(0, Math.floor(samples / rate));
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

const PX_PER_SECOND = 18;
const PX_PER_BAR = 4;
const MAX_BUCKETS = 8192;

type DraftMode =
  | { kind: "boundary"; chunkId: string; to: number; original: number }
  | { kind: "range"; from: number; to: number }
  | null;

/** Editor / Vertical waveform（APP-03 Seek / APP-05 境界・範囲）。 */
export function Waveform({
  document,
  waveform,
  peaks,
  peaksRequestId,
  playbackPosition,
  capturedUntil,
  persistedUntil,
  recording,
  syncMode,
  onUserScroll,
  onResync,
  onCollapse,
  onCommand,
  selectedChunkIds,
  onSelectChunk,
  activeSegmentId = null,
  recognitionLocks = [],
  readOnly = false,
}: WaveformProps) {
  const hideHint = useShortcutHint("波形を隠す", "toggleWaveform");
  const total = document?.audio?.totalSamples ?? 1;
  const rate = document?.audio?.sampleRate ?? 16_000;
  const scrollRef = useRef<HTMLDivElement>(null);
  const laneRef = useRef<HTMLDivElement>(null);
  const pendingZoomAnchor = useRef<{
    sampleRatio: number;
    viewportY: number;
  } | null>(null);
  const requestId = useRef(1);
  const requestedBuckets = useRef(0);
  const ignoreScroll = useRef(false);
  const [draft, setDraft] = useState<DraftMode>(null);
  const [boundaryError, setBoundaryError] = useState<string | null>(null);
  const dragKind = useRef<"none" | "boundary" | "range">("none");
  /** キーボードで選んでいるチャンク境界（そのチャンクの終わり, §16.20.2）。 */
  const [focusedBoundary, setFocusedBoundary] = useState<string | null>(null);
  const boundaryRefs = useRef(new Map<string, HTMLButtonElement>());
  /** Shift+↑↓ を押し続けた回数（段階的な加速）。 */
  const boundaryRepeats = useRef(0);
  const [view, setView] = useState({ top: 0, height: 0 });
  // 拡大率とチャンネル別は、開き直しても残す（この PC に保存。UX-09）。
  const [initialPrefs] = useState(loadWaveformPrefs);
  const [zoom, setZoom] = useState(initialPrefs.zoom);
  const [perChannel, setPerChannel] = useState(initialPrefs.perChannel);
  useEffect(() => {
    saveWaveformPrefs({ zoom, perChannel });
  }, [zoom, perChannel]);
  const canShowChannelView = (document?.audio?.channels ?? 1) > 1;
  const effectivePerChannel = canShowChannelView && perChannel;
  const seconds = total / rate;
  const laneHeight = waveformLaneHeight(
    seconds,
    PX_PER_SECOND,
    zoom,
    view.height,
  );
  const wantBuckets = Math.min(
    MAX_BUCKETS,
    Math.max(120, Math.round(laneHeight / PX_PER_BAR)),
  );

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const measure = () =>
      setView({ top: el.scrollTop, height: el.clientHeight });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (!document?.audio) return;
    if (
      waveform?.state === "ready" &&
      isCurrentWaveformPeakResponse(
        peaksRequestId,
        requestId.current - 1,
        peaks,
        wantBuckets,
      ) &&
      requestedBuckets.current === wantBuckets
    ) {
      return;
    }
    requestedBuckets.current = wantBuckets;
    const id = requestId.current;
    requestId.current += 1;
    void onCommand({
      type: "RequestWaveform",
      requestId: id,
      from: 0,
      to: document.audio.totalSamples,
      buckets: wantBuckets,
      perChannel: effectivePerChannel,
    });
  }, [
    document,
    waveform?.state,
    peaks,
    peaksRequestId,
    onCommand,
    wantBuckets,
    effectivePerChannel,
  ]);

  const followPosition = recording ? capturedUntil : playbackPosition;
  useEffect(() => {
    if (syncMode !== "synced" || !scrollRef.current) return;
    const el = scrollRef.current;
    const ratio = Math.min(1, Math.max(0, followPosition / total));
    ignoreScroll.current = true;
    el.scrollTop = Math.max(0, ratio * laneHeight - el.clientHeight / 2);
    requestAnimationFrame(() => {
      ignoreScroll.current = false;
    });
  }, [followPosition, recording, syncMode, total, laneHeight]);

  useEffect(() => {
    const anchor = pendingZoomAnchor.current;
    const el = scrollRef.current;
    const lane = laneRef.current;
    if (!anchor || !el || !lane) return;
    const viewportTop = el.getBoundingClientRect().top + anchor.viewportY;
    const nextLaneTop = lane.getBoundingClientRect().top;
    const nextScroll = anchoredScrollTop(
      el.scrollTop,
      nextLaneTop,
      anchor.sampleRatio,
      lane.getBoundingClientRect().height,
      viewportTop,
    );
    pendingZoomAnchor.current = null;
    ignoreScroll.current = true;
    el.scrollTop = nextScroll;
    requestAnimationFrame(() => {
      ignoreScroll.current = false;
    });
  }, [zoom, laneHeight]);

  const setZoomAt = (nextValue: number, clientY?: number) => {
    const el = scrollRef.current;
    const lane = laneRef.current;
    const nextZoom = clampWaveformZoom(nextValue);
    if (nextZoom === zoom) return;
    if (el && lane) {
      const viewportRect = el.getBoundingClientRect();
      const laneRect = lane.getBoundingClientRect();
      const pointerY =
        clientY == null
          ? Math.max(0, Math.min(el.clientHeight, el.clientHeight / 2))
          : Math.max(0, Math.min(el.clientHeight, clientY - viewportRect.top));
      const sampleRatio = Math.max(
        0,
        Math.min(
          1,
          (viewportRect.top + pointerY - laneRect.top) /
            Math.max(1, laneRect.height),
        ),
      );
      pendingZoomAnchor.current = {
        sampleRatio,
        viewportY: pointerY,
      };
    }
    setZoom(nextZoom);
  };

  const sampleAtClientY = (clientY: number): number => {
    const lane = laneRef.current;
    if (!lane) return 0;
    const rect = lane.getBoundingClientRect();
    const ratio = Math.max(
      0,
      Math.min(1, (clientY - rect.top) / Math.max(1, rect.height)),
    );
    return Math.round(ratio * total);
  };

  const onScroll = (event: UIEvent<HTMLDivElement>) => {
    const el = event.currentTarget;
    setView({ top: el.scrollTop, height: el.clientHeight });
    if (ignoreScroll.current) return;
    if (event.currentTarget.scrollTop === 0 && syncMode === "synced") return;
    onUserScroll();
  };

  const commitDraft = async () => {
    if (!draft) return;
    setBoundaryError(null);
    if (draft.kind === "boundary") {
      const result = await onCommand({
        type: "MoveChunkBoundary",
        chunkId: draft.chunkId,
        to: draft.to,
      });
      if (result.status === "rejected") {
        setBoundaryError(result.message || "境界を動かせません");
        return;
      }
    } else {
      const from = Math.min(draft.from, draft.to);
      const to = Math.max(draft.from, draft.to);
      if (to <= from) return;
      const result = await onCommand({
        type: "ReRecognizeRange",
        from,
        to,
      });
      if (result.status === "rejected") {
        setBoundaryError(result.message || "範囲を再認識できません");
        return;
      }
    }
    setDraft(null);
  };

  const cancelDraft = () => {
    setDraft(null);
    setBoundaryError(null);
    dragKind.current = "none";
  };

  const extendRange = (direction: "up" | "down") => {
    if (!document?.audio) return;
    const step = selectionStepSamples(rate, zoom);
    const next = nudgeWaveformRange(
      draft?.kind === "range" ? { anchor: draft.from, focus: draft.to } : null,
      playbackPosition,
      direction,
      step,
      document.audio.totalSamples,
    );
    if (!next) return;
    setBoundaryError(null);
    setDraft({ kind: "range", from: next.anchor, to: next.focus });
  };

  const chunkList = document?.chunks ?? [];
  /** 境界の前後のチャンクが再認識でロックされている（境界を動かせない, §16.23.5）。 */
  const boundaryLocked = (chunkId: string) => {
    const index = chunkList.findIndex((c) => c.id === chunkId);
    const chunk = chunkList[index];
    const next = chunkList[index + 1];
    if (!chunk || !next) return true;
    return recognitionLocks.some((lock) => {
      const { before, target, after } = lock.window;
      const spans = [target, before, after].filter(
        (w): w is { kind: "audio"; start: number; end: number } =>
          "start" in w,
      );
      return spans.some((w) => w.start < next.end && w.end > chunk.start);
    });
  };
  const focusBoundary = (chunkId: string) => {
    setFocusedBoundary(chunkId);
    const el = boundaryRefs.current.get(chunkId);
    el?.focus({ preventScroll: true });
    el?.scrollIntoView?.({ block: "nearest" });
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const onBoundary =
      (event.target as HTMLElement).dataset.boundaryId ?? null;
    // Shift+←→: 前後のチャンク境界へ（チャンク単位の移動）。
    if (
      event.shiftKey &&
      (event.key === "ArrowLeft" || event.key === "ArrowRight")
    ) {
      event.preventDefault();
      event.stopPropagation();
      const id = adjacentBoundary(
        chunkList,
        onBoundary,
        playbackPosition,
        event.key === "ArrowRight" ? "next" : "prev",
      );
      if (!id) return;
      if (draft?.kind === "boundary" && draft.chunkId !== id) cancelDraft();
      focusBoundary(id);
      return;
    }
    // 境界にフォーカスがあるとき、Shift+↑↓ で仮境界を動かす（表示倍率の粒度・押し続けで加速）。
    if (
      onBoundary &&
      event.shiftKey &&
      (event.key === "ArrowUp" || event.key === "ArrowDown")
    ) {
      event.preventDefault();
      event.stopPropagation();
      if (readOnly || boundaryLocked(onBoundary)) {
        setBoundaryError(
          readOnly
            ? "読み取り専用です"
            : "再認識中の区間に接する境界は動かせません",
        );
        return;
      }
      boundaryRepeats.current = event.repeat ? boundaryRepeats.current + 1 : 0;
      const step = boundaryStepSamples(rate, zoom, boundaryRepeats.current);
      const chunk = chunkList.find((c) => c.id === onBoundary);
      if (!chunk) return;
      const base =
        draft?.kind === "boundary" && draft.chunkId === onBoundary
          ? draft
          : {
              kind: "boundary" as const,
              chunkId: onBoundary,
              to: chunk.end,
              original: chunk.end,
            };
      const next = nudgeBoundary(
        chunkList,
        onBoundary,
        base.to,
        event.key === "ArrowDown" ? step : -step,
        rate,
      );
      if (next == null) return;
      setBoundaryError(null);
      setDraft({ ...base, to: next });
      return;
    }
    const shiftArrow =
      event.shiftKey && (event.key === "ArrowUp" || event.key === "ArrowDown");
    if (shiftArrow && draft?.kind !== "boundary") {
      event.preventDefault();
      event.stopPropagation();
      extendRange(event.key === "ArrowDown" ? "down" : "up");
      return;
    }
    if (!draft) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      cancelDraft();
      return;
    }
    // Shift+Enter（Enter も可）で確定。境界の確定は前後のチャンクの再認識を始める。
    if (event.key === "Enter") {
      event.preventDefault();
      event.stopPropagation();
      void commitDraft();
    }
  };

  const onCanvasClick = (event: MouseEvent<HTMLDivElement>) => {
    if (dragKind.current !== "none") return;
    if ((event.target as HTMLElement).dataset.boundary === "1") return;
    const position = sampleAtClientY(event.clientY);
    void onCommand({ type: "Seek", position });
  };

  const onBoundaryPointerDown = (
    event: MouseEvent<HTMLButtonElement>,
    chunkId: string,
    original: number,
  ) => {
    event.preventDefault();
    event.stopPropagation();
    dragKind.current = "boundary";
    setBoundaryError(null);
    setDraft({ kind: "boundary", chunkId, to: original, original });
  };

  const onPointerMove = (event: MouseEvent<HTMLDivElement>) => {
    if (dragKind.current === "boundary" && draft?.kind === "boundary") {
      setDraft({ ...draft, to: sampleAtClientY(event.clientY) });
    }
    if (dragKind.current === "range" && draft?.kind === "range") {
      setDraft({ ...draft, to: sampleAtClientY(event.clientY) });
    }
  };

  const onPointerUp = () => {
    if (dragKind.current === "range" || dragKind.current === "boundary") {
      // 仮境界 / 範囲は Enter で確定（16.23.6）
      dragKind.current = "none";
    }
  };

  const onRangeStart = (event: MouseEvent<HTMLDivElement>) => {
    if ((event.target as HTMLElement).dataset.boundary === "1") return;
    if (event.shiftKey) {
      event.preventDefault();
      dragKind.current = "range";
      const at = sampleAtClientY(event.clientY);
      setBoundaryError(null);
      setDraft({ kind: "range", from: at, to: at });
    }
  };

  const playTop = (playbackPosition / total) * 100;
  const segmentBands = segmentHighlights(
    document?.segments ?? [],
    total,
    playbackPosition,
    activeSegmentId,
  );
  const persistTop = (persistedUntil / total) * 100;
  const captureTop = (capturedUntil / total) * 100;
  const buckets = peaks[0]?.max.length ?? 0;
  const chunks = document?.chunks ?? [];
  const channelPeaksIncomplete = Boolean(
    effectivePerChannel &&
    document?.audio &&
    waveform?.state === "ready" &&
    peaksRequestId === requestId.current - 1 &&
    peaks.length < document.audio.channels,
  );

  const draftTop =
    draft?.kind === "boundary"
      ? (draft.to / total) * 100
      : draft?.kind === "range"
        ? (Math.min(draft.from, draft.to) / total) * 100
        : null;
  const draftHeight =
    draft?.kind === "range"
      ? (Math.abs(draft.to - draft.from) / total) * 100
      : null;
  const rangePreview =
    draft?.kind === "range" && document?.audio
      ? recognitionWindowPreview(
          draft.from,
          draft.to,
          document.audio.totalSamples,
          document.chunks.flatMap((chunk) => [chunk.start, chunk.end]),
        )
      : null;

  const peakPaths = useMemo(() => {
    if (buckets === 0 || peaks.length === 0) return [];
    const lanes = effectivePerChannel ? peaks : peaks.slice(0, 1);
    return lanes.map((lane) => {
      const parts: string[] = [];
      for (let i = 0; i < buckets; i += 1) {
        const amp = Math.max(
          Math.abs(lane.max[i] ?? 0),
          Math.abs(lane.min[i] ?? 0),
        );
        const width = Math.max(1, Math.sqrt(amp) * 100);
        parts.push(
          `M${(50 - width / 2).toFixed(1)} ${i}h${width.toFixed(1)}v0.6h-${width.toFixed(1)}z`,
        );
      }
      return parts.join("");
    });
  }, [peaks, buckets, effectivePerChannel]);
  const tickStep = seconds > 1800 ? 60 : seconds > 300 ? 15 : 5;
  const ticks: number[] = [];
  for (let t = 0; t <= seconds; t += tickStep) ticks.push(t);
  const laneOffset = laneRef.current?.offsetTop ?? 0;
  const fromRatio = Math.max(
    0,
    Math.min(1, (view.top - laneOffset) / Math.max(1, laneHeight)),
  );
  const toRatio = Math.max(
    0,
    Math.min(
      1,
      (view.top + view.height - laneOffset) / Math.max(1, laneHeight),
    ),
  );
  const fromSample = fromRatio * total;
  const toSample = Math.max(fromSample, toRatio * total);

  return (
    <aside
      className={styles.pane}
      aria-label="縦型波形"
    >
      <div className={styles.header}>
        <div className={styles.headRow}>
          <h2 className={styles.title}>波形</h2>
          <span className={styles.spacer} />
          {onCollapse && (
            <IconButton
              icon={PanelRightClose}
              label={hideHint}
              onClick={onCollapse}
            />
          )}
        </div>
        <div className={styles.toolRow}>
          {canShowChannelView && (
            <button
              type="button"
              className={styles.channelToggle}
              aria-pressed={effectivePerChannel}
              onClick={() => setPerChannel((value) => !value)}
            >
              {effectivePerChannel ? "統合" : "チャンネル別"}
            </button>
          )}
          <div className={styles.zoomControls} aria-label="波形の拡大縮小">
            <button
              type="button"
              className={styles.zoomButton}
              aria-label="波形を縮小"
              title="波形を縮小（Ctrl+ホイール下）"
              disabled={zoom <= 0.5}
              onClick={() => setZoomAt(zoom - 0.25)}
            >
              <Minus size={13} aria-hidden="true" />
            </button>
            <span className={styles.zoomValue}>{Math.round(zoom * 100)}%</span>
            <button
              type="button"
              className={styles.zoomButton}
              aria-label="波形を拡大"
              title="波形を拡大（Ctrl+ホイール上）"
              disabled={zoom >= 4}
              onClick={() => setZoomAt(zoom + 0.25)}
            >
              <Plus size={13} aria-hidden="true" />
            </button>
            <button
              type="button"
              className={styles.zoomButton}
              aria-label="波形の倍率をリセット"
              title="波形の倍率を100%に戻す"
              disabled={zoom === 1}
              onClick={() => setZoomAt(1)}
            >
              <RotateCcw size={12} aria-hidden="true" />
            </button>
          </div>
          {syncMode === "synced" ? (
            <span className={styles.sync}>
              <Link2 size={14} aria-hidden="true" />
              {recording ? "録音に追従" : "同期中"}
            </span>
          ) : (
            <button type="button" className={styles.resync} onClick={onResync}>
              <Link2Off size={14} aria-hidden="true" />
              同期に戻す
            </button>
          )}
        </div>
      </div>
      <div
        ref={scrollRef}
        className={styles.canvas}
        tabIndex={0}
        onScroll={onScroll}
        onClick={onCanvasClick}
        onMouseDown={onRangeStart}
        onMouseMove={onPointerMove}
        onMouseUp={onPointerUp}
        onKeyDown={onKeyDown}
        onWheel={(event) => {
          if (!event.ctrlKey && !event.metaKey) return;
          event.preventDefault();
          setZoomAt(zoom + (event.deltaY < 0 ? 0.25 : -0.25), event.clientY);
        }}
        role="application"
        aria-label="波形。クリックで再生位置を移動。Shift+↑↓で範囲、Shift+Enterで再認識。Shift+←→でチャンク境界へ移り、Shift+↑↓で境界を移動。境界はドラッグでも動かせる"
      >
        <div
          ref={laneRef}
          className={styles.lane}
          style={{ height: `${laneHeight}px` }}
        >
          {segmentBands.map((band) => (
            <div
              key={band.id}
              className={
                band.active
                  ? `${styles.segmentBand} ${styles.segmentBandOn}`
                  : styles.segmentBand
              }
              style={{ top: `${band.top}%`, height: `${band.height}%` }}
              data-segment-band={band.id}
              data-active={band.active ? "true" : "false"}
              title={band.active ? "この発話の区間" : undefined}
            />
          ))}
          {document?.audio &&
            ticks.map((t) => (
              <span
                key={t}
                className={styles.tick}
                style={{ top: `${((t * rate) / total) * 100}%` }}
              >
                {formatShort(t * rate, rate)}
              </span>
            ))}
          <div className={styles.axis} />
          {peakPaths.length > 0 && (
            <div
              className={styles.peakGrid}
              style={{
                gridTemplateColumns: `repeat(${peakPaths.length}, minmax(0, 1fr))`,
              }}
              aria-label={effectivePerChannel ? "チャンネル別波形" : "統合波形"}
            >
              {peakPaths.map((path, index) => (
                <div className={styles.peakChannel} key={index}>
                  <svg
                    className={styles.channelPeaks}
                    viewBox={`0 0 100 ${buckets}`}
                    preserveAspectRatio="none"
                    aria-hidden="true"
                  >
                    <path d={path} />
                  </svg>
                  {effectivePerChannel && (
                    <span className={styles.channelLabel}>CH {index + 1}</span>
                  )}
                </div>
              ))}
            </div>
          )}
          {chunks.map((chunk) => (
            <button
              key={chunk.id}
              type="button"
              className={[
                styles.chunkLabel,
                selectedChunkIds?.has(chunk.id) ? styles.chunkLabelOn : "",
              ]
                .filter(Boolean)
                .join(" ")}
              style={{ top: `${(chunk.end / total) * 100}%` }}
              aria-pressed={selectedChunkIds?.has(chunk.id) ?? false}
              aria-label={`チャンク区切り ${formatShort(chunk.end, rate)}`}
              onMouseDown={(event) => event.stopPropagation()}
              onClick={(event) => {
                event.stopPropagation();
                onSelectChunk?.(chunk.id, event);
              }}
            >
              {formatShort(chunk.end, rate)}
            </button>
          ))}
          {chunks.slice(0, -1).map((chunk) => {
            const provisional =
              draft?.kind === "boundary" && draft.chunkId === chunk.id
                ? draft.to
                : chunk.end;
            return (
              <button
                key={chunk.id}
                ref={(el) => {
                  if (el) boundaryRefs.current.set(chunk.id, el);
                  else boundaryRefs.current.delete(chunk.id);
                }}
                type="button"
                data-boundary="1"
                data-boundary-id={chunk.id}
                className={[
                  styles.boundary,
                  focusedBoundary === chunk.id ? styles.boundaryFocused : "",
                ]
                  .filter(Boolean)
                  .join(" ")}
                style={{ top: `${(provisional / total) * 100}%` }}
                tabIndex={focusedBoundary === chunk.id ? 0 : -1}
                title={`境界 ${formatSample(provisional, rate)}`}
                aria-label={`チャンク境界 ${formatSample(provisional, rate)}`}
                aria-keyshortcuts="Shift+ArrowUp Shift+ArrowDown Shift+Enter Escape Shift+ArrowLeft Shift+ArrowRight"
                onFocus={() => setFocusedBoundary(chunk.id)}
                onBlur={(e) => {
                  const next = e.relatedTarget as HTMLElement | null;
                  if (!next?.dataset.boundaryId) setFocusedBoundary(null);
                }}
                onMouseDown={(e) => {
                  setFocusedBoundary(chunk.id);
                  onBoundaryPointerDown(e, chunk.id, chunk.end);
                }}
              />
            );
          })}
          {rangePreview && (
            <ContextWindow preview={rangePreview} total={total} />
          )}
          {!rangePreview &&
            draft?.kind === "range" &&
            draftTop != null &&
            draftHeight != null && (
              <div
                className={styles.rangeDraft}
                style={{ top: `${draftTop}%`, height: `${draftHeight}%` }}
              />
            )}
          {!draft && recognitionLocks?.[0] && (
            <ContextWindow preview={recognitionLocks[0].window} total={total} />
          )}
          {draft?.kind === "boundary" && draftTop != null && (
            <>
              <div
                className={styles.boundaryDraft}
                style={{ top: `${draftTop}%` }}
              />
              <span
                className={styles.boundaryTime}
                style={{ top: `${draftTop}%` }}
                aria-live="polite"
              >
                {formatSample(draft.to, rate)}（
                {draft.to >= draft.original ? "+" : "−"}
                {(Math.abs(draft.to - draft.original) / rate).toFixed(2)}秒）
              </span>
            </>
          )}
          {recording && (
            <>
              <div
                className={styles.persistMark}
                style={{ top: `${persistTop}%` }}
                title={`永続化 ${formatSample(persistedUntil, rate)}`}
              />
              <div
                className={styles.unpersisted}
                style={{
                  top: `${persistTop}%`,
                  height: `${Math.max(0, captureTop - persistTop)}%`,
                }}
                title="未永続化区間"
              />
              <div
                className={styles.headMark}
                style={{ top: `${captureTop}%` }}
                title={`録音先頭 ${formatSample(capturedUntil, rate)}`}
              />
              <span
                className={styles.latestLabel}
                style={{ top: `${captureTop}%` }}
              >
                最新 {formatSample(capturedUntil, rate)}
              </span>
            </>
          )}
          <div
            className={styles.playhead}
            style={{ top: `${playTop}%` }}
            title={`再生 ${formatSample(playbackPosition, rate)}`}
          />
        </div>
        {(boundaryError ||
          draft ||
          focusedBoundary ||
          recognitionLocks.length > 0 ||
          channelPeaksIncomplete ||
          waveform?.state === "preparing" ||
          waveform?.state === "failed") && (
          <div className={styles.note}>
            {boundaryError
              ? boundaryError
              : draft?.kind === "range"
                ? "Shift+Enter で再認識 / Esc で取消"
                : draft
                  ? "Shift+Enter で境界を確定して再認識 / Esc で取消"
                  : focusedBoundary
                    ? "Shift+↑↓ で境界を移動 / Shift+←→ で隣の境界へ"
                    : recognitionLocks.length > 0
                    ? "再認識中（前・指定・後）"
                    : channelPeaksIncomplete
                      ? "一部のチャンネルの波形を取得できません"
                      : waveform?.state === "preparing"
                        ? "波形を準備中…"
                        : (waveform?.reason ?? "波形の取得に失敗")}
          </div>
        )}
      </div>
      <div className={styles.footer}>
        {document?.audio ? (
          <>
            表示範囲{" "}
            <span className={styles.range}>
              {formatShort(fromSample, rate)} – {formatShort(toSample, rate)}
            </span>
          </>
        ) : (
          "音声なし"
        )}
      </div>
    </aside>
  );
}

/** 再認識の前・指定・後。音声が無い側は Null と表示する。 */
function ContextWindow({
  preview,
  total,
}: {
  preview: RecognitionPreview;
  total: number;
}) {
  if (total <= 0) return null;
  const top = (preview.target.start / total) * 100;
  const height = ((preview.target.end - preview.target.start) / total) * 100;
  return (
    <>
      {preview.before.kind === "audio" && (
        <div
          className={styles.contextBand}
          data-context="before"
          style={{
            top: `${(preview.before.start / total) * 100}%`,
            height: `${((preview.before.end - preview.before.start) / total) * 100}%`,
          }}
        >
          <span className={styles.contextTag}>前</span>
        </div>
      )}
      {preview.before.kind === "null" && (
        <span
          className={styles.nullTag}
          data-context="before-null"
          style={{ top: `${top}%` }}
        >
          Null
        </span>
      )}
      <div
        className={styles.rangeDraft}
        data-context="target"
        style={{ top: `${top}%`, height: `${height}%` }}
      >
        <span className={styles.rangeTag}>指定</span>
      </div>
      {preview.after.kind === "audio" && (
        <div
          className={styles.contextBand}
          data-context="after"
          style={{
            top: `${(preview.after.start / total) * 100}%`,
            height: `${((preview.after.end - preview.after.start) / total) * 100}%`,
          }}
        >
          <span className={styles.contextTag}>後</span>
        </div>
      )}
      {preview.after.kind === "null" && (
        <span
          className={`${styles.nullTag} ${styles.nullTagEnd}`}
          data-context="after-null"
          style={{ top: `${top + height}%` }}
        >
          Null
        </span>
      )}
    </>
  );
}
