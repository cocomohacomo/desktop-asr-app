import type { SegmentView } from "@desktop-asr/contract";

/** Voiceprint enrollment requires an explicitly selected, precise single-speaker utterance. */
export function canEnrollVoiceprintFromSegment(
  segment: Pick<SegmentView, "start" | "end" | "timePrecision" | "speakerSpans" | "locked">,
  sampleRate: number,
  hasAudio: boolean,
  readOnly: boolean,
): boolean {
  if (!hasAudio || readOnly || segment.locked) return false;
  if (!Number.isFinite(sampleRate) || sampleRate <= 0) return false;
  if (segment.timePrecision !== "segment" || segment.end <= segment.start) {
    return false;
  }
  if ((segment.end - segment.start) / sampleRate < 3) return false;
  return new Set(segment.speakerSpans.map((span) => span.speakerId)).size <= 1;
}
