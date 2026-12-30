import { t } from "../locales/index.ts";
import type { LoopMode, PlaybackView } from "@desktop-asr/contract";

/**
 * 再生の操作（再生・一時停止・停止）とループのしかた（なし・発話・A-B）は別の軸。
 * ループの切り替えは「なし」と「くり返し」の 2 つ。くり返すのは、A-B があれば A-B、なければ発話。
 */
export const LOOP_LABEL: Record<LoopMode, string> = {
  off: t("playbackMode.loopLabelOff"),
  segment: t("playbackMode.loopLabelSegment"),
  range: t("playbackMode.loopLabelRange"),
};

/** A-B の点が両方あり、A < B か。 */
export function hasLoopPoints(
  playback: PlaybackView | null | undefined,
): boolean {
  const a = playback?.loopA ?? null;
  const b = playback?.loopB ?? null;
  return a !== null && b !== null && a < b;
}

/** 切り替えた後のループのしかた。 */
export function nextLoopMode(
  current: LoopMode,
  pointsReady: boolean,
): LoopMode {
  if (current !== "off") return "off";
  return pointsReady ? "range" : "segment";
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
