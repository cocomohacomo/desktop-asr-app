import type { SegmentView } from "@desktop-asr/contract";
import { graphemes } from "./textOffsets.ts";

export interface SpeakerTextPart {
  text: string;
  speaker: string | null;
}

export function primarySpeakerLabel(
  segment: Pick<SegmentView, "speakerSpans">,
  names: ReadonlyMap<string, string>,
): string {
  const speakerIds = new Set(segment.speakerSpans.map((span) => span.speakerId));
  if (speakerIds.size > 1) {
    const namedSpeakers = [...speakerIds].filter((id) => id !== null).length;
    const includesUnassigned = speakerIds.has(null);
    if (namedSpeakers === 0) return "未割当";
    return includesUnassigned
      ? "複数（" + namedSpeakers + "人・未割当を含む）"
      : "複数（" + namedSpeakers + "人）";
  }
  const first = segment.speakerSpans[0]?.speakerId;
  if (!first) return "未割当";
  return names.get(first) ?? "話者";
}

/** Project speaker-span grapheme ranges into text fragments without changing text. */
export function speakerTextParts(
  segment: Pick<SegmentView, "text" | "speakerSpans">,
  names: ReadonlyMap<string, string>,
): SpeakerTextPart[] {
  const units = graphemes(segment.text);
  const spans = [...segment.speakerSpans].sort(
    (a, b) => a.from - b.from || a.to - b.to,
  );
  const parts: SpeakerTextPart[] = [];
  let cursor = 0;
  for (const span of spans) {
    const from = Math.max(cursor, Math.min(units.length, span.from));
    const to = Math.max(from, Math.min(units.length, span.to));
    if (from > cursor) {
      parts.push({ text: units.slice(cursor, from).join(""), speaker: null });
    }
    if (to > from) {
      parts.push({
        text: units.slice(from, to).join(""),
        speaker: span.speakerId
          ? (names.get(span.speakerId) ?? "話者")
          : "未割当",
      });
    }
    cursor = Math.max(cursor, to);
  }
  if (cursor < units.length) {
    parts.push({ text: units.slice(cursor).join(""), speaker: null });
  }
  return parts.length > 0 ? parts : [{ text: segment.text, speaker: null }];
}
