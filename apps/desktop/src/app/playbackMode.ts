import type { LoopMode, PlaybackView } from "@desktop-asr/contract";
import { tr } from "../i18n.ts";
import { latestEndsOf, startedIndex } from "./timelineView.ts";

/**
 * 再生の操作（再生・一時停止・停止）とループのしかた（なし・発話・A-B）は別の軸。
 * ループの切り替えは「なし」と「くり返し」の 2 つ。くり返すのは、A-B があれば A-B、なければ発話。
 */
export const LOOP_LABEL: Record<LoopMode, string> = {
  off: tr("playbackMode.loopLabelOff"),
  segment: tr("playbackMode.loopLabelSegment"),
  range: tr("playbackMode.loopLabelRange"),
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

/** 発話の並び（開始順）の中で、位置を含む発話の id。重なって話していれば、後から始まったほう。 */
export function segmentAt(
  segments: readonly { id: string; start: number; end: number }[],
  position: number,
): string | null {
  const ends = latestEndsOf(segments);
  // そこまでの発話がどれも終わっていれば、含むものは無い。
  for (let i = startedIndex(segments, position); i >= 0 && ends[i]! > position; i -= 1) {
    if (segments[i]!.end > position) return segments[i]!.id;
  }
  return null;
}
