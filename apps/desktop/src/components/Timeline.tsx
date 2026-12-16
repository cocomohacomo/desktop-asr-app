import type { DocumentView, PlaybackView } from "@desktop-asr/contract";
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
import { formatShort } from "../app/format.ts";
import { primarySpeakerLabel } from "../app/speakerText.ts";
import {
  anchoredScroll,
  bandColor,
  clampZoom,
  pxPerSecond,
  saveTimelineZoom,
  speakerColorIndex,
  tickStepSeconds,
  TIMELINE_DEFAULT_ZOOM,
  TIMELINE_PAD as PAD,
  TIMELINE_ZOOM_PX_PER_SEC,
  timelineY,
  visibleRange,
} from "../app/timelineView.ts";
import { type StreamStore, useStreamValue } from "../app/useStreamVisuals.ts";
import { IconButton } from "./IconButton.tsx";
import styles from "./Timeline.module.css";

export interface TimelineProps {
  document: DocumentView | null;
  playback: PlaybackView | null;
  store: StreamStore;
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
}
/** 表示範囲の外にも描いておく高さ（px）。 */
const OVERSCAN = 400;

/**
 * 縦タイムライン（APP-01 v3.0, 波形ビューの代わり）。
 * 縦軸が時間で、セグメントを話者の色の帯で描く。上に話者の凡例（番号は Alt+数字）。
 * Ctrl+ホイール・Ctrl+= / Ctrl+- / Ctrl+0 で拡大・縮小・元に戻す。帯を押すと本文のその発話へ。
 */
export function Timeline({
  document,
  playback,
  store,
  zoom,
  onZoomChange,
  activeSegmentId,
  selectedSegments,
  onSeek,
  onJumpToSegment,
  scrollRef: outerScrollRef,
}: TimelineProps) {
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
    let frame = 0;
    const update = () => {
      frame = 0;
      setView({ top: el.scrollTop, height: el.clientHeight });
    };
    const onScroll = () => {
      if (!frame) frame = requestAnimationFrame(update);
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
    el.addEventListener("wheel", onWheel, { passive: false });
    update();
    return () => {
      if (frame) cancelAnimationFrame(frame);
      resize.disconnect();
      el.removeEventListener("scroll", onScroll);
      el.removeEventListener("wheel", onWheel);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const currentZoom = useRef(zoom);
  currentZoom.current = zoom;

  // Ctrl+= / Ctrl+- / Ctrl+0（ブラウザの拡大ではなくタイムラインの拡大）。
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey) || event.altKey) return;
      const key = event.key;
      let next: number | null = null;
      if (key === "=" || key === "+" || key === ";") next = currentZoom.current + 1;
      else if (key === "-" || key === "_") next = currentZoom.current - 1;
      else if (key === "0") next = TIMELINE_DEFAULT_ZOOM;
      if (next === null) return;
      event.preventDefault();
      zoomRef.current(next);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const jumpRef = useRef({ onJumpToSegment, onSeek });
  jumpRef.current = { onJumpToSegment, onSeek };
  const onJump = useMemo(
    () => (segmentId: string, start: number) => {
      jumpRef.current.onJumpToSegment(segmentId);
      jumpRef.current.onSeek(start);
    },
    [],
  );

  const fromSample = Math.max(0, ((view.top - OVERSCAN - PAD) / pps) * rate);
  const toSample = ((view.top + view.height + OVERSCAN - PAD) / pps) * rate;
  const [first, last] = visibleRange(segments, fromSample, toSample);
  const step = tickStepSeconds(pps);
  const ticks: number[] = [];
  for (
    let t = Math.max(0, Math.floor(fromSample / rate / step) * step);
    t * rate <= Math.min(toSample, totalSamples);
    t += step
  ) {
    ticks.push(t);
  }

  return (
    <aside className={styles.timeline} aria-label="タイムライン">
      <div className={styles.head}>
        <ol className={styles.legend} aria-label="話者（番号は Alt+数字）">
          {speakers.map((speaker) => (
            <li key={speaker.id} className={styles.legendItem}>
              <span
                className={styles.swatch}
                style={{ background: `var(--speaker-${colors.get(speaker.id)})` }}
                aria-hidden="true"
              />
              <span className={styles.legendNo}>{colors.get(speaker.id)}</span>
              <span className={styles.legendName} title={speaker.name}>
                {speaker.name}
              </span>
            </li>
          ))}
          {speakers.length === 0 && (
            <li className={styles.legendEmpty}>話者なし</li>
          )}
        </ol>
        <div className={styles.zoom}>
          <IconButton
            icon={Minus}
            label="縮小（Ctrl+-）"
            disabled={zoom <= 0}
            onClick={() => zoomTo(zoom - 1)}
          />
          <button
            type="button"
            className={styles.zoomValue}
            title="元の拡大率に戻す（Ctrl+0）"
            onClick={() => zoomTo(TIMELINE_DEFAULT_ZOOM)}
          >
            {pps}px/秒
          </button>
          <IconButton
            icon={Plus}
            label="拡大（Ctrl+=）"
            disabled={zoom >= TIMELINE_ZOOM_PX_PER_SEC.length - 1}
            onClick={() => zoomTo(zoom + 1)}
          />
        </div>
      </div>
      <div ref={scrollRef} className={styles.scroll}>
        <div
          className={styles.track}
          style={{ height }}
          onClick={(event) => {
            if (event.target !== event.currentTarget) return;
            const rect = event.currentTarget.getBoundingClientRect();
            const y = event.clientY - rect.top - PAD;
            onSeek(Math.max(0, Math.min(totalSamples, (y / pps) * rate)));
          }}
        >
          {ticks.map((t) => (
            <div
              key={t}
              className={styles.tick}
              style={{ top: toY(t * rate) }}
              aria-hidden="true"
            >
              <span className={styles.tickLabel}>
                {formatShort(t * rate, rate)}
              </span>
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
            onJump={onJump}
          />
          <Playhead
            store={store}
            toY={toY}
            following={playback?.mode === "segmentLoop"}
            scrollRef={scrollRef}
          />
        </div>
      </div>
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
  onJump: (segmentId: string, start: number) => void;
}) {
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
            aria-label={`${primarySpeakerLabel(segment, names)} ${formatShort(segment.start, rate)}〜${formatShort(segment.end, rate)}`}
            title={`${primarySpeakerLabel(segment, names)} ${formatShort(segment.start, rate)}〜${formatShort(segment.end, rate)}`}
            onClick={() => onJump(segment.id, segment.start)}
          />
        );
      })}
    </>
  );
});

/** 再生位置の横線。再生中に表示範囲から出たら追いかける。 */
function Playhead({
  store,
  toY,
  following,
  scrollRef,
}: {
  store: StreamStore;
  toY: (samples: number) => number;
  following: boolean;
  scrollRef: RefObject<HTMLDivElement | null>;
}) {
  const position = useStreamValue(store, (v) => v.playbackPosition);
  const y = toY(position);
  useEffect(() => {
    const el = scrollRef.current;
    if (!el || !following) return;
    if (y < el.scrollTop || y > el.scrollTop + el.clientHeight - 24) {
      el.scrollTop = Math.max(0, y - el.clientHeight / 3);
    }
  }, [y, following, scrollRef]);
  return (
    <div className={styles.playhead} style={{ top: y }} aria-hidden="true" />
  );
}
