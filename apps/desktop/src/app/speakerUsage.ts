import type { SegmentView } from "@desktop-asr/contract";
import { tr } from "../i18n.ts";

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

/**
 * 話者ごとの発言時間（サンプル数）。1 つの発話に話者が混ざるときは、文字数の割合で分ける。
 * 未割当は "" で数える。
 */
export function speakerTalkTime(
  segments: readonly Pick<SegmentView, "speakerSpans" | "start" | "end" | "text">[],
): Map<string, number> {
  const time = new Map<string, number>();
  for (const segment of segments) {
    const length = Math.max(0, segment.end - segment.start);
    const spans = segment.speakerSpans.filter((s) => s.to > s.from);
    const total = spans.reduce((sum, s) => sum + (s.to - s.from), 0);
    if (spans.length === 0 || total === 0) {
      const id = segment.speakerSpans[0]?.speakerId ?? "";
      time.set(id, (time.get(id) ?? 0) + length);
      continue;
    }
    for (const span of spans) {
      const id = span.speakerId ?? "";
      time.set(id, (time.get(id) ?? 0) + (length * (span.to - span.from)) / total);
    }
  }
  return time;
}

/** 発言時間の表示（例: 1時間2分 / 3分12秒 / 45秒）。 */
export function formatTalkTime(samples: number, rate: number): string {
  const seconds = Math.round(samples / Math.max(1, rate));
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  const s = seconds % 60;
  if (h > 0) return tr("speakerUsage.formatTalkTime", { h, m });
  if (m > 0) return tr("speakerUsage.formatTalkTime2", { m, s });
  return tr("speakerUsage.formatTalkTime3", { s });
}
