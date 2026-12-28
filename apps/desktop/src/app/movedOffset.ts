/**
 * 文字が差し替わった後の、選択の端の位置（UTF-16）。前後の変わらない文字に合わせる。
 * end: 範囲の終わり。差し替わった所の終わりちょうどなら、後ろの文字に付けて動かす。
 */
export function movedOffset(before: string, after: string, offset: number, end: boolean): number {
  const max = Math.min(before.length, after.length);
  let head = 0;
  while (head < max && before[head] === after[head]) head += 1;
  let tail = 0;
  while (
    tail < max - head &&
    before[before.length - 1 - tail] === after[after.length - 1 - tail]
  ) {
    tail += 1;
  }
  const shifted = offset + after.length - before.length;
  const inTail = offset >= before.length - tail;
  if (offset < head || (offset === head && !(end && inTail))) return offset;
  if (inTail) return shifted;
  return Math.min(offset, after.length - tail);
}
