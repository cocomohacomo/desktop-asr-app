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
