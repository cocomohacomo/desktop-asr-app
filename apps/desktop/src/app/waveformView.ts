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
