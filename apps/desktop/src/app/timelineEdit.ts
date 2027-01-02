// タイムライン編集モードの対象（チャンクと、文字の無い所）と、その選択。
import type { ChunkEdge, SampleSpan } from "@desktop-asr/contract";
import { chunkEdgeRange, type TimelineBoundary } from "./timelineView.ts";

/** 編集する対象。`segment` は本文の文字、`timeline` は音声の区間。 */
export type EditMode = "segment" | "timeline";

interface Span extends SampleSpan {
  id: string;
}

/** カーソルの位置。`anchor` があれば、そこから `at` までの範囲を選んでいる。 */
export interface TimelineCaret {
  at: number;
  anchor: number | null;
}

/** 選んでいる範囲。無ければ null。 */
export function caretRange({ at, anchor }: TimelineCaret): SampleSpan | null {
  return anchor === null || anchor === at
    ? null
    : { start: Math.min(at, anchor), end: Math.max(at, anchor) };
}

/** `to` へ動かす。`extend` なら、今の位置（選んでいれば、その起点）から選ぶ。 */
export function movedCaret(caret: TimelineCaret, to: number, extend: boolean): TimelineCaret {
  return { at: to, anchor: extend ? (caret.anchor ?? caret.at) : null };
}

/** 始まりと終わりの時刻（時刻順、重なりは 1 つ）。 */
export function edgesOf(spans: readonly SampleSpan[]): number[] {
  return [...new Set(spans.flatMap((s) => [s.start, s.end]))].sort((a, b) => a - b);
}

/** `points`（時刻順）のうち、`at` の次（前）の位置。無ければ `within` の端。 */
export function nextPoint(
  points: readonly number[],
  at: number,
  direction: -1 | 1,
  within: SampleSpan,
): number {
  const inside = points.filter((p) => p >= within.start && p <= within.end);
  return direction < 0
    ? (inside.findLast((p) => p < at) ?? within.start)
    : (inside.find((p) => p > at) ?? within.end);
}

/** `at` にあるもの。どこにも入っていなければ、そこで終わるもの。 */
export function spanAt<T extends SampleSpan>(spans: readonly T[], at: number): T | null {
  return spans.find((s) => s.start <= at && at < s.end) ?? spans.find((s) => s.end === at) ?? null;
}

/** `at` より後（前）の、文字の無い所。いま選んでいる所は飛ばす。 */
export function nextGap(
  gaps: readonly SampleSpan[],
  at: number,
  range: SampleSpan | null,
  direction: -1 | 1,
): SampleSpan | null {
  const chosen = (g: SampleSpan) => range !== null && g.start === range.start && g.end === range.end;
  const found =
    direction < 0
      ? gaps.findLast((g) => !chosen(g) && g.start < (range?.start ?? at))
      : gaps.find((g) => !chosen(g) && g.end > (range?.end ?? at));
  return found ?? null;
}

/** つかんでいる端。チャンクの端か、チャンクの中の発話の境目。 */
export type Grip = { kind: "edge"; chunkId: string; edge: ChunkEdge } | { kind: "inner"; segmentId: string };

/** 端の今の位置と、動かせる範囲。 */
export interface GripRange {
  at: number;
  min: number;
  max: number;
}

/** 端を動かせる範囲。文書に無くなっていれば null。 */
export function gripRange(
  grip: Grip,
  document: { chunks: readonly Span[]; segments: readonly Span[] },
  boundaries: readonly TimelineBoundary[],
  rate: number,
  total: number,
): GripRange | null {
  if (grip.kind === "inner") {
    const found = boundaries.find((b) => b.kind === "segment" && b.id === grip.segmentId);
    // 両側に少しずつ残す。
    const margin = Math.round(rate * 0.1);
    return found
      ? { at: found.at, min: Math.min(found.at, found.min + margin), max: Math.max(found.at, found.max - margin) }
      : null;
  }
  const index = document.chunks.findIndex((c) => c.id === grip.chunkId);
  const range = chunkEdgeRange(document.chunks, document.segments, index, grip.edge, rate, total);
  return range && { at: range.at, min: range.limits[0], max: range.limits[1] };
}

/** 境界の一覧（`timelineBoundaries`）での名前。隣と離れた端は載っていないので null。 */
export function boundaryKeyOf(grip: Grip, chunks: readonly Span[]): string | null {
  if (grip.kind === "inner") return `segment:${grip.segmentId}`;
  const index = chunks.findIndex((c) => c.id === grip.chunkId);
  if (grip.edge === "end") return index < chunks.length - 1 ? `chunk:${grip.chunkId}` : null;
  const before = chunks[index - 1];
  return before && before.end === chunks[index]?.start ? `chunk:${before.id}` : null;
}

/** 境界の一覧のものをつかむ。 */
export const gripOf = (boundary: TimelineBoundary): Grip =>
  boundary.kind === "chunk"
    ? { kind: "edge", chunkId: boundary.id, edge: "end" }
    : { kind: "inner", segmentId: boundary.id };
