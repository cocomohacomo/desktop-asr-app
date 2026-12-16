/**
 * 左ペインのチャンク一覧の仮想化（R3）。開いたチャンクは発話の数だけ高くなるので、
 * 行ごとの高さの累積から見える範囲を選ぶ。高さは CSS の固定値と合わせる。
 */
export const CHUNK_ROW_HEIGHT = 44;
export const SEGMENT_ROW_HEIGHT = 44;
/** 開いたチャンクの発話の欄の上下の余白と下線。 */
export const SEGMENTS_PADDING = 9;
/** これより多いチャンクで仮想化する（少なければ全部描く）。 */
export const VIRTUALIZE_CHUNKS_OVER = 150;

/** チャンクの行（開いていれば発話の欄も）の高さ。発話が 0 件でも空の 1 行を出す。 */
export function groupHeight(open: boolean, segmentRows: number): number {
  if (!open) return CHUNK_ROW_HEIGHT;
  return (
    CHUNK_ROW_HEIGHT +
    SEGMENTS_PADDING +
    Math.max(1, segmentRows) * SEGMENT_ROW_HEIGHT
  );
}

/** 各行の上端（長さは行数 + 1。最後が全体の高さ）。 */
export function groupOffsets(heights: readonly number[]): number[] {
  const offsets = [0];
  for (const h of heights) offsets.push(offsets.at(-1)! + h);
  return offsets;
}

/** 見える行の範囲 [start, end)（上下に overscan 行の余裕）。 */
export function groupWindow(
  offsets: readonly number[],
  scrollTop: number,
  viewport: number,
  overscan = 6,
): { start: number; end: number } {
  const count = offsets.length - 1;
  if (count <= 0) return { start: 0, end: 0 };
  const first = upperBound(offsets, scrollTop) - 1;
  const last = upperBound(offsets, scrollTop + viewport) - 1;
  return {
    start: Math.max(0, Math.min(count, first) - overscan),
    end: Math.min(count, Math.max(0, last) + 1 + overscan),
  };
}

/** offsets の中で value より大きい最初の位置。 */
function upperBound(offsets: readonly number[], value: number): number {
  let lo = 0;
  let hi = offsets.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (offsets[mid]! <= value) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}
