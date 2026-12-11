import type { SegmentView } from "@desktop-asr/contract";

/** 話者ごとの参照数（その話者の span を持つ Segment の数）。未割当は "" で数える。 */
export function speakerUsage(
  segments: readonly Pick<SegmentView, "speakerSpans">[],
): Map<string, number> {
  const usage = new Map<string, number>();
  for (const segment of segments) {
    const ids = new Set(segment.speakerSpans.map((s) => s.speakerId ?? ""));
    for (const id of ids) usage.set(id, (usage.get(id) ?? 0) + 1);
  }
  return usage;
}
