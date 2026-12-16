/**
 * 本文内の検索（Ctrl+F・F3 / Shift+F3、v3.0 §5.6）。
 * 大文字・小文字と全角・半角の英数字は区別しない。位置は発話の中の UTF-16 位置。
 */
export interface TextMatch {
  segmentId: string;
  from: number;
  to: number;
}

/** 比べるための形（長さを変えない変換だけ: 全角英数記号 → 半角、小文字化）。 */
function fold(text: string): string {
  let out = "";
  for (const ch of text) {
    const code = ch.charCodeAt(0);
    const half =
      ch.length === 1 && code >= 0xff01 && code <= 0xff5e
        ? String.fromCharCode(code - 0xfee0)
        : ch;
    const lower = half.toLowerCase();
    out += lower.length === half.length ? lower : half;
  }
  return out;
}

/** 本文のすべての一致（重ならないもの、出てくる順）。上限を超えたら打ち切る。 */
export function findMatches(
  segments: readonly { id: string; text: string }[],
  query: string,
  limit = 5000,
): TextMatch[] {
  const needle = fold(query);
  if (needle.length === 0) return [];
  const out: TextMatch[] = [];
  for (const segment of segments) {
    const hay = fold(segment.text);
    let at = hay.indexOf(needle);
    while (at >= 0) {
      out.push({ segmentId: segment.id, from: at, to: at + needle.length });
      if (out.length >= limit) return out;
      at = hay.indexOf(needle, at + needle.length);
    }
  }
  return out;
}

/**
 * 次（1）・前（-1）の一致の添字。いまの一致が無ければ、キャレットの発話から数える。
 * 端まで行ったら反対の端へ回る。一致が無ければ -1。
 */
export function stepMatch(
  matches: readonly TextMatch[],
  current: number,
  direction: 1 | -1,
  order: readonly string[] = [],
  caretSegmentId: string | null = null,
): number {
  const n = matches.length;
  if (n === 0) return -1;
  if (current >= 0 && current < n) return (current + direction + n) % n;
  if (caretSegmentId) {
    const position = new Map(order.map((id, i) => [id, i] as const));
    const at = position.get(caretSegmentId) ?? -1;
    if (direction === 1) {
      const next = matches.findIndex(
        (m) => (position.get(m.segmentId) ?? -1) >= at,
      );
      return next >= 0 ? next : 0;
    }
    for (let i = n - 1; i >= 0; i -= 1) {
      if ((position.get(matches[i]!.segmentId) ?? -1) <= at) return i;
    }
    return n - 1;
  }
  return direction === 1 ? 0 : n - 1;
}
