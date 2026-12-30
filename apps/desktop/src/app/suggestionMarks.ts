import { t } from "../locales/index.ts";
import type { SegmentView, SuggestionView } from "@desktop-asr/contract";
import { graphemes } from "./textOffsets.ts";

export interface MarkedRun {
  text: string;
  speaker: string | null;
  suggestions: SuggestionView[];
  /** この断片から新しい段落が始まる。 */
  start?: boolean;
}

function clamp(value: number, length: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.max(0, Math.min(length, Math.trunc(value)));
}

/** 話者区間と同じ規則で、書記素ごとの話者名を付ける。 */
function speakerLabels(
  segment: Pick<SegmentView, "speakerSpans">,
  names: ReadonlyMap<string, string>,
  length: number,
): Array<string | null> {
  const labels: Array<string | null> = Array.from({ length }, () => null);
  const spans = [...segment.speakerSpans].sort(
    (a, b) => a.from - b.from || a.to - b.to,
  );
  let cursor = 0;
  for (const span of spans) {
    const from = Math.max(cursor, Math.min(length, span.from));
    const to = Math.max(from, Math.min(length, span.to));
    const label = span.speakerId
      ? (names.get(span.speakerId) ?? t("common.speaker"))
      : t("common.unassigned");
    for (let index = from; index < to; index += 1) labels[index] = label;
    cursor = Math.max(cursor, to);
  }
  return labels;
}

/**
 * 本文を話者区間・候補・段落の始まりの境界で分ける。候補のある断片だけをマーカーにする。
 */
export function markedTextRuns(
  segment: Pick<SegmentView, "text" | "speakerSpans" | "paragraphStarts">,
  names: ReadonlyMap<string, string>,
  suggestions: readonly SuggestionView[],
): MarkedRun[] {
  const units = graphemes(segment.text);
  const length = units.length;
  const labels = speakerLabels(segment, names, length);
  const visible = suggestions.filter(
    (item) => clamp(item.to, length) > clamp(item.from, length),
  );
  const covering = units.map((_, index) =>
    visible.filter(
      (item) =>
        clamp(item.from, length) <= index && index < clamp(item.to, length),
    ),
  );
  const starts = new Set(segment.paragraphStarts);
  const runs: MarkedRun[] = [];
  let start = 0;
  const same = (index: number) =>
    !starts.has(index) &&
    labels[index] === labels[start] &&
    covering[index]!.map((item) => item.id).join("\0") ===
      covering[start]!.map((item) => item.id).join("\0");
  for (let index = 1; index <= length; index += 1) {
    if (index < length && same(index)) continue;
    runs.push({
      text: units.slice(start, index).join(""),
      speaker: labels[start] ?? null,
      suggestions: covering[start] ?? [],
      ...(start > 0 && starts.has(start) ? { start: true } : {}),
    });
    start = index;
  }
  return runs.length > 0
    ? runs
    : [{ text: segment.text, speaker: null, suggestions: [] }];
}
