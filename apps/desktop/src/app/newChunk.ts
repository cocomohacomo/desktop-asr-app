// 文字の無い所に新しいチャンクを作る範囲（ADR-0002 I-26）。
import type { SampleSpan } from "@desktop-asr/contract";
import { NEW_CHUNK_MIN_MS, NEW_CHUNK_SPAN_SECONDS } from "./limits.ts";

type Spans = readonly SampleSpan[];

/** 作れるいちばん短い長さ（サンプル）。 */
export const shortestChunk = (rate: number) => Math.ceil((rate * NEW_CHUNK_MIN_MS) / 1000);

/** `within` の中で、発話の無い所（作れる長さのあるもの、時刻順）。 */
export function emptyGaps(segments: Spans, within: SampleSpan, rate: number): SampleSpan[] {
  const shortest = shortestChunk(rate);
  const gaps: SampleSpan[] = [];
  let from = within.start;
  const add = (to: number) => {
    if (to - from >= shortest) gaps.push({ start: from, end: to });
  };
  // 同時に話した所は始まりの順に重なっているので、終わりはいちばん後ろを持つ。
  for (const s of segments.toSorted((a, b) => a.start - b.start)) {
    if (s.start >= within.end) break;
    if (s.end <= from) continue;
    add(s.start);
    from = Math.max(from, s.end);
  }
  add(within.end);
  return gaps;
}

/** `at` を含む所。無ければ null。 */
export function gapAt(gaps: Spans, at: number): SampleSpan | null {
  return gaps.find((g) => g.start <= at && at <= g.end) ?? null;
}

/** `at` にいちばん近い所。 */
export function nearestGap(gaps: Spans, at: number): SampleSpan | null {
  const distance = (g: SampleSpan) => Math.max(g.start - at, at - g.end, 0);
  return gaps.reduce<SampleSpan | null>(
    (best, g) => (best && distance(best) <= distance(g) ? best : g),
    null,
  );
}

/** はじめに選んでおく範囲: 空いた所の全体。長ければ `at` の周りだけ。 */
export function firstSpan(gap: SampleSpan, at: number, rate: number): SampleSpan {
  const length = Math.round(rate * NEW_CHUNK_SPAN_SECONDS);
  if (gap.end - gap.start <= length) return gap;
  const start = Math.min(Math.max(Math.round(at - length / 2), gap.start), gap.end - length);
  return { start, end: start + length };
}

/** 端を `to` へ動かした範囲（空いた所からも、作れる長さからも外れない）。 */
export function movedEdge(
  span: SampleSpan,
  gap: SampleSpan,
  edge: "start" | "end",
  to: number,
  rate: number,
): SampleSpan {
  const shortest = shortestChunk(rate);
  const at = Math.round(to);
  return edge === "start"
    ? { ...span, start: Math.max(gap.start, Math.min(at, span.end - shortest)) }
    : { ...span, end: Math.min(gap.end, Math.max(at, span.start + shortest)) };
}

/** ドラッグで引いた範囲。短すぎれば `firstSpan`。 */
export function draggedSpan(gap: SampleSpan, from: number, to: number, rate: number): SampleSpan {
  const inside = (at: number) => Math.round(Math.min(gap.end, Math.max(gap.start, at)));
  const span = { start: inside(Math.min(from, to)), end: inside(Math.max(from, to)) };
  return span.end - span.start < shortestChunk(rate) ? firstSpan(gap, from, rate) : span;
}
