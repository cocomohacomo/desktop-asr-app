import type { SegmentView } from "@desktop-asr/contract";

type Seg = Pick<SegmentView, "id" | "text">;

/** 前から続く同じ文字数（サロゲートペアの途中では切らない）。 */
function commonPrefix(a: string, b: string): number {
  const max = Math.min(a.length, b.length);
  let n = 0;
  while (n < max && a[n] === b[n]) n += 1;
  const code = n > 0 ? a.charCodeAt(n - 1) : 0;
  return code >= 0xd800 && code <= 0xdbff ? n - 1 : n;
}

/**
 * 元に戻す・やり直しの後にキャレットを置く所: 変わった部分の終わり（発話と UTF-16 位置）。
 * 本文が同じで話者などだけが変わったときは、その発話の先頭。何も変わっていなければ null。
 * 文書の差分は変わっていない発話のオブジェクトを保つので、同じものは読み飛ばす。
 */
export function changedPoint(
  before: readonly Seg[],
  after: readonly Seg[],
): { segmentId: string; codeUnit: number; textChanged: boolean } | null {
  let i = 0;
  while (i < before.length && i < after.length && before[i] === after[i]) i += 1;
  if (i >= before.length && i >= after.length) return null;
  const now = after[i];
  const old = before[i];
  if (!now) {
    const last = after.at(-1);
    return last
      ? { segmentId: last.id, codeUnit: last.text.length, textChanged: true }
      : null;
  }
  if (!old) return { segmentId: now.id, codeUnit: now.text.length, textChanged: true };
  if (now.id !== old.id && now.text !== old.text) {
    // 分割を戻した（つながった）・結合を戻した（分かれた）: つなぎ目。
    if (now.text.startsWith(old.text)) {
      return { segmentId: now.id, codeUnit: old.text.length, textChanged: true };
    }
    if (old.text.startsWith(now.text) && after[i + 1]) {
      return { segmentId: after[i + 1]!.id, codeUnit: 0, textChanged: true };
    }
    // 発話ごと消えた・戻った。
    return before.some((s) => s.id === now.id)
      ? { segmentId: now.id, codeUnit: 0, textChanged: true }
      : { segmentId: now.id, codeUnit: now.text.length, textChanged: true };
  }
  if (now.text === old.text) return { segmentId: now.id, codeUnit: 0, textChanged: false };
  const head = commonPrefix(old.text, now.text);
  const rest = Math.min(old.text.length, now.text.length) - head;
  let tail = 0;
  while (
    tail < rest &&
    old.text[old.text.length - 1 - tail] === now.text[now.text.length - 1 - tail]
  ) {
    tail += 1;
  }
  let codeUnit = now.text.length - tail;
  const code = now.text.charCodeAt(codeUnit);
  if (codeUnit < now.text.length && code >= 0xdc00 && code <= 0xdfff) codeUnit += 1;
  return { segmentId: now.id, codeUnit, textChanged: true };
}
