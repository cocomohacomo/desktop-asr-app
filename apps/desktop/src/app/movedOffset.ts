import { previousBoundary } from "./textOffsets.ts";

/** 文字を 1 つずつ比べる上限（前と後の文字数の積）。超えたら、長さの割合で合わせる。 */
const COMPARE_LIMIT = 4_000_000;

/**
 * 差し替わった部分の中の位置を、同じ文字の並びに合わせる。直前の文字が残っていればその後ろ、
 * 直後の文字が残っていればその前、どちらも無ければ手前で残っている文字の後ろ。
 */
function alignedOffset(before: string, after: string, offset: number): number {
  const [n, m] = [before.length, after.length];
  if (n === 0 || m === 0) return 0;
  if (n * m > COMPARE_LIMIT) return Math.round((offset / n) * m);
  // 後ろから数えた、共通する文字の並びの長さ。
  const width = m + 1;
  const common = new Uint16Array((n + 1) * width);
  for (let i = n - 1; i >= 0; i -= 1) {
    for (let j = m - 1; j >= 0; j -= 1) {
      common[i * width + j] =
        before[i] === after[j]
          ? common[(i + 1) * width + j + 1]! + 1
          : Math.max(common[(i + 1) * width + j]!, common[i * width + j + 1]!);
    }
  }
  let kept = 0;
  /** 直前の文字が残っている。 */
  let previous = false;
  for (let i = 0, j = 0; i < n && j < m; ) {
    if (before[i] === after[j]) {
      if (i >= offset) return i === offset && !previous ? j : kept;
      i += 1;
      j += 1;
      kept = j;
      previous = i === offset;
    } else if (common[(i + 1) * width + j]! >= common[i * width + j + 1]!) i += 1;
    else j += 1;
  }
  return kept;
}

/** 文字（書記素）の途中なら、その前へ。途中の位置は文書の範囲に直せず、キャレットを戻せない。 */
function onCharacter(text: string, offset: number): number {
  return offset > 0 && offset < text.length ? previousBoundary(text, offset + 1) : offset;
}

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
  if (offset < head || (offset === head && !(end && inTail))) return onCharacter(after, offset);
  if (inTail) return onCharacter(after, shifted);
  const inner = alignedOffset(
    before.slice(head, before.length - tail),
    after.slice(head, after.length - tail),
    offset - head,
  );
  return onCharacter(after, head + inner);
}
