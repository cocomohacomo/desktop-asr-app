// タイムライン編集モードの対象（チャンクと、文字の無い所）と、その選択。
import type { ChunkEdge, SampleSpan } from "@desktop-asr/contract";
import { emptyGaps } from "./newChunk.ts";
import { chunkEdgeRange, type TimelineBoundary } from "./timelineView.ts";

/** 編集する対象。`segment` は本文の文字、`timeline` は音声の区間。 */
export type EditMode = "segment" | "timeline";

/** タイムラインで選ぶ 1 つ分。`segmentIds` は文書順。 */
export interface TimelineUnit extends SampleSpan {
  key: string;
  /** 文字の無い所なら null。 */
  chunkId: string | null;
  segmentIds: string[];
}

interface Span extends SampleSpan {
  id: string;
}

/** 文字のあるチャンクと、その間の文字の無い所（時刻順）。`within` は音声の残す範囲。 */
export function timelineUnits(
  chunks: readonly Span[],
  segments: readonly Span[],
  within: SampleSpan | null,
  rate: number,
): TimelineUnit[] {
  const units = chunks.map(
    (c): TimelineUnit => ({ key: c.id, chunkId: c.id, start: c.start, end: c.end, segmentIds: [] }),
  );
  for (const segment of segments) {
    let lo = 0;
    let hi = units.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (units[mid]!.end <= segment.start) lo = mid + 1;
      else hi = mid;
    }
    const unit = units[lo];
    if (unit && unit.start <= segment.start) unit.segmentIds.push(segment.id);
  }
  const written = units.filter((u) => u.segmentIds.length > 0);
  const gaps = within ? emptyGaps([...written, ...segments], within, rate) : [];
  return [
    ...written,
    ...gaps.map((g): TimelineUnit => ({ ...g, key: `gap:${g.start}`, chunkId: null, segmentIds: [] })),
  ].sort((a, b) => a.start - b.start);
}

/** 選んだものの覚え方。操作でチャンクが作り直されても、同じ所を選び直せるように時刻も持つ。 */
export interface UnitRef {
  key: string;
  at: number;
}

export const refOf = (unit: TimelineUnit): UnitRef => ({
  key: unit.key,
  at: (unit.start + unit.end) / 2,
});

/** その時刻のもの（無ければ、いちばん近いもの）の番号。何も無ければ -1。 */
export function unitIndexAt(units: readonly SampleSpan[], at: number): number {
  let best = -1;
  let distance = Infinity;
  units.forEach((u, i) => {
    const away = Math.max(u.start - at, at - u.end + 1, 0);
    if (away < distance) [best, distance] = [i, away];
  });
  return best;
}

export function unitIndex(units: readonly TimelineUnit[], ref: UnitRef): number {
  const same = units.findIndex((u) => u.key === ref.key);
  return same >= 0 ? same : unitIndexAt(units, ref.at);
}

export type UnitMove = "prev" | "next" | "prevGap" | "nextGap" | "first" | "last";

/** `index` から移る先。無ければ動かない。 */
export function movedIndex(units: readonly TimelineUnit[], index: number, move: UnitMove): number {
  const last = units.length - 1;
  const gap = (u: TimelineUnit) => u.chunkId === null;
  switch (move) {
    case "prev":
      return Math.max(0, index - 1);
    case "next":
      return Math.min(last, index + 1);
    case "first":
      return Math.min(0, last);
    case "last":
      return last;
    case "prevGap": {
      const found = units.slice(0, Math.max(0, index)).findLastIndex(gap);
      return found < 0 ? index : found;
    }
    case "nextGap": {
      const found = units.findIndex((u, i) => i > index && gap(u));
      return found < 0 ? index : found;
    }
  }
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
