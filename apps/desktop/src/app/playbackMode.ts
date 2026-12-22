import type { LoopMode, PlaybackView } from "@desktop-asr/contract";

/**
 * 再生の操作（再生・一時停止・停止）とループのしかた（なし・発話・A-B）は別の軸。
 * ループの切り替えは なし → 発話 → A-B（点が両方あるとき）→ なし の順。
 */
export const LOOP_ORDER: readonly LoopMode[] = ["off", "segment", "range"];

export const LOOP_LABEL: Record<LoopMode, string> = {
  off: "ループなし",
  segment: "発話ループ",
  range: "A-B ループ",
};

/** A-B の点が両方あり、A < B か。 */
export function hasLoopPoints(
  playback: PlaybackView | null | undefined,
): boolean {
  const a = playback?.loopA ?? null;
  const b = playback?.loopB ?? null;
  return a !== null && b !== null && a < b;
}

/** 次のループのしかた。A-B は点が揃っているときだけ選ぶ。 */
export function nextLoopMode(
  current: LoopMode,
  pointsReady: boolean,
): LoopMode {
  const start = LOOP_ORDER.indexOf(current);
  for (let step = 1; step <= LOOP_ORDER.length; step += 1) {
    const next = LOOP_ORDER[(start + step) % LOOP_ORDER.length]!;
    if (next !== "range" || pointsReady) return next;
  }
  return current;
}

export function isPlaying(playback: PlaybackView | null | undefined): boolean {
  return playback?.mode === "playing";
}

/** 並んだ発話から、位置を含む発話の id（二分探索）。 */
export function segmentAt(
  segments: readonly { id: string; start: number; end: number }[],
  position: number,
): string | null {
  let lo = 0;
  let hi = segments.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const s = segments[mid]!;
    if (position < s.start) hi = mid - 1;
    else if (position >= s.end) lo = mid + 1;
    else return s.id;
  }
  return null;
}
