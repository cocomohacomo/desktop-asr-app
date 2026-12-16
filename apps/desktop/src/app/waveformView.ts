export const MIN_WAVEFORM_ZOOM = 0.5;
export const MAX_WAVEFORM_ZOOM = 4;
export const WAVEFORM_ZOOM_STEP = 0.25;

export function clampWaveformZoom(value: number): number {
  if (!Number.isFinite(value)) return 1;
  const clamped = Math.min(MAX_WAVEFORM_ZOOM, Math.max(MIN_WAVEFORM_ZOOM, value));
  return Math.round(clamped / WAVEFORM_ZOOM_STEP) * WAVEFORM_ZOOM_STEP;
}

export function waveformLaneHeight(
  durationSeconds: number,
  pixelsPerSecond: number,
  zoom: number,
  minimumHeight: number,
): number {
  const safeDuration = Number.isFinite(durationSeconds)
    ? Math.max(0, durationSeconds)
    : 0;
  const safePixelsPerSecond = Number.isFinite(pixelsPerSecond)
    ? Math.max(1, pixelsPerSecond)
    : 1;
  return Math.max(
    minimumHeight,
    Math.round(safeDuration * safePixelsPerSecond * clampWaveformZoom(zoom)),
  );
}

/** Keep the sample under the pointer at the same viewport Y after a zoom. */
export function anchoredScrollTop(
  currentScrollTop: number,
  newLaneTop: number,
  sampleRatio: number,
  newLaneHeight: number,
  pointerViewportY: number,
): number {
  const newSampleViewportY = newLaneTop + sampleRatio * newLaneHeight;
  const delta = newSampleViewportY - pointerViewportY;
  return Math.max(0, currentScrollTop + delta);
}

export interface SegmentSpan {
  id: string;
  start: number;
  end: number;
}

export interface SegmentHighlight {
  id: string;
  top: number;
  height: number;
  active: boolean;
}

/**
 * 各発話のサンプル区間を波形上の帯にする。
 * 本文で選ばれている発話を優先し、無ければ再生位置を含む発話を濃くする。
 */
export function segmentHighlights(
  segments: readonly SegmentSpan[],
  totalSamples: number,
  position: number,
  activeId: string | null,
): SegmentHighlight[] {
  if (!(totalSamples > 0)) return [];
  const chosen = segments.some((segment) => segment.id === activeId)
    ? activeId
    : (segments.find(
        (segment) => position >= segment.start && position < segment.end,
      )?.id ??
      segments.find(
        (segment) => position >= segment.start && position <= segment.end,
      )?.id ??
      null);
  const bands: SegmentHighlight[] = [];
  for (const segment of segments) {
    if (!(segment.end > segment.start)) continue;
    bands.push({
      id: segment.id,
      top: (segment.start / totalSamples) * 100,
      height: ((segment.end - segment.start) / totalSamples) * 100,
      active: segment.id === chosen,
    });
  }
  return bands;
}

/** 倍率 1 で 1 秒。拡大すると細かく、縮小すると粗くする（16.20.2）。 */
export function selectionStepSamples(
  sampleRate: number,
  zoom: number,
): number {
  const seconds = 1 / clampWaveformZoom(zoom);
  return Math.max(1, Math.round(sampleRate * seconds));
}

/**
 * Shift+↑↓の範囲。`anchor` は起点、`focus` は動かす端。
 * 端に当たって動けない最初の一押しは範囲を作らない。
 */
export function nudgeWaveformRange(
  current: { anchor: number; focus: number } | null,
  origin: number,
  direction: "up" | "down",
  step: number,
  total: number,
): { anchor: number; focus: number } | null {
  if (total <= 0 || step <= 0) return current;
  const clamp = (value: number) =>
    Math.min(total, Math.max(0, Math.round(value)));
  const anchor = clamp(current ? current.anchor : origin);
  const focus = clamp(current ? current.focus : anchor);
  const next = clamp(focus + (direction === "down" ? step : -step));
  if (!current && next === anchor) return null;
  return { anchor, focus: next };
}

export type ContextPreview =
  | { kind: "null" }
  | { kind: "audio"; start: number; end: number };

export interface RecognitionPreview {
  before: ContextPreview;
  target: { start: number; end: number };
  after: ContextPreview;
}

/**
 * 再認識の前・指定・後（16.2）。
 * 音声の先頭・末尾に接する側は Null で埋める。
 */
export function recognitionWindowPreview(
  from: number,
  to: number,
  total: number,
  edges: readonly number[],
): RecognitionPreview | null {
  const start = Math.min(from, to);
  const end = Math.max(from, to);
  if (total <= 0 || end <= start || start < 0 || end > total) return null;
  const marks = [0, total, ...edges].filter(
    (edge) => edge >= 0 && edge <= total,
  );
  const beforeStart = marks.reduce(
    (best, edge) => (edge < start ? Math.max(best, edge) : best),
    0,
  );
  const afterEnd = marks.reduce(
    (best, edge) => (edge > end ? Math.min(best, edge) : best),
    total,
  );
  return {
    before:
      start <= 0 || beforeStart >= start
        ? { kind: "null" }
        : { kind: "audio", start: beforeStart, end: start },
    target: { start, end },
    after:
      end >= total || afterEnd <= end
        ? { kind: "null" }
        : { kind: "audio", start: end, end: afterEnd },
  };
}

export function isCurrentWaveformPeakResponse(
  responseRequestId: number | null,
  expectedRequestId: number,
  lanes: readonly { max: readonly number[] }[],
  expectedBuckets: number,
): boolean {
  return (
    responseRequestId === expectedRequestId &&
    lanes.length > 0 &&
    lanes.every((lane) => lane.max.length === expectedBuckets)
  );
}

/**
 * 境界を Shift+↑↓ で動かす幅（§16.20.2）。表示倍率に応じた粒度（範囲選択と同じ）に、
 * 押し続けたときの段階的な加速を掛ける（キーを離すと基準に戻る）。
 * `repeats` は押し続けた回数（キーの自動反復の数。最初の一押しは 0）。
 */
export function boundaryStepSamples(
  sampleRate: number,
  zoom: number,
  repeats: number,
): number {
  const base = selectionStepSamples(sampleRate, zoom);
  const factor = repeats < 6 ? 1 : repeats < 16 ? 2 : repeats < 30 ? 4 : 8;
  return base * factor;
}

/**
 * 仮境界の次の位置。隣のチャンクの中に収める（両端から `margin` 以上離す）。
 * 動かせる境界（最後のチャンク以外の終わり）でなければ `null`。
 */
export function nudgeBoundary(
  chunks: readonly { id: string; start: number; end: number }[],
  chunkId: string,
  current: number,
  delta: number,
  margin: number,
): number | null {
  const index = chunks.findIndex((c) => c.id === chunkId);
  const chunk = chunks[index];
  const next = chunks[index + 1];
  if (!chunk || !next) return null;
  const min = chunk.start + margin;
  const max = next.end - margin;
  if (max <= min) return current;
  return Math.min(max, Math.max(min, Math.round(current + delta)));
}

/**
 * Shift+←→ で移る境界（チャンク単位, §16.20.2）。境界は最後以外のチャンクの終わり。
 * 今の境界が無ければ、`position`（再生位置）より後（→）・前（←）の最も近い境界。
 */
export function adjacentBoundary(
  chunks: readonly { id: string; end: number }[],
  currentChunkId: string | null,
  position: number,
  direction: "prev" | "next",
): string | null {
  const boundaries = chunks.slice(0, -1);
  if (boundaries.length === 0) return null;
  const at =
    currentChunkId == null
      ? -1
      : boundaries.findIndex((c) => c.id === currentChunkId);
  if (at >= 0) {
    const to = at + (direction === "next" ? 1 : -1);
    return boundaries[Math.max(0, Math.min(boundaries.length - 1, to))]!.id;
  }
  if (direction === "next") {
    return (boundaries.find((c) => c.end > position) ?? boundaries.at(-1))!.id;
  }
  return ([...boundaries].reverse().find((c) => c.end < position) ??
    boundaries[0])!.id;
}
