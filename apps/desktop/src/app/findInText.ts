import { needsSpaceBetween } from "./paragraphs.ts";
import { codeUnitFromGrapheme } from "./textOffsets.ts";

/** 1 つの発話の中の範囲（UTF-16 位置）。 */
export interface TextPart {
  segmentId: string;
  from: number;
  to: number;
}

/**
 * 本文内の検索（Ctrl+F・F3 / Shift+F3、v3.0 §5.6）。
 * 大文字・小文字と全角・半角の英数字は区別しない。位置は発話の中の UTF-16 位置。
 */
export interface TextMatch extends TextPart {
  /** 段落の中で次の発話へ続く一致の、続きの部分。 */
  rest?: TextPart[];
}

/** 一致の部分（発話ごと）。 */
export function matchParts(match: TextMatch): TextPart[] {
  const { rest = [], ...first } = match;
  return [first, ...rest];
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

type Seg = { id: string; text: string; paragraphStarts?: number[] };

/** 段落の中の、発話の一部（from は発話の中の UTF-16 位置）。 */
interface Piece {
  segmentId: string;
  from: number;
  text: string;
}

/** 段落の発話を、発話の途中から始まる段落でさらに分ける。 */
function splitAtStarts(segments: readonly Seg[]): Piece[][] {
  const out: Piece[][] = [[]];
  for (const { id, text, paragraphStarts = [] } of segments) {
    const cuts = [0, ...paragraphStarts.map((at) => codeUnitFromGrapheme(text, at)), text.length];
    for (let i = 0; i + 1 < cuts.length; i += 1) {
      if (i > 0) out.push([]);
      out.at(-1)!.push({ segmentId: id, from: cuts[i]!, text: text.slice(cuts[i], cuts[i + 1]) });
    }
  }
  return out;
}

/** 段落の発話を画面と同じ 1 つの文章につなげ、文章の中の位置を発話の位置に戻せるようにする。 */
function joinParagraph(segments: readonly Piece[]) {
  let text = "";
  const starts: number[] = [];
  segments.forEach((segment, i) => {
    if (i > 0 && needsSpaceBetween(segments[i - 1]!.text, segment.text)) text += " ";
    starts.push(text.length);
    text += segment.text;
  });
  const partsOf = (from: number, to: number): TextPart[] =>
    segments.flatMap((segment, i) => {
      const start = starts[i]!;
      const a = Math.max(from, start) - start;
      const b = Math.min(to, start + segment.text.length) - start;
      return b > a
        ? [{ segmentId: segment.segmentId, from: segment.from + a, to: segment.from + b }]
        : [];
    });
  return { text, partsOf };
}

/**
 * 本文のすべての一致（重ならないもの、出てくる順）。上限を超えたら打ち切る。
 * 発話の境目は画面では見えないので、段落の中では境目をまたぐ一致も見つける。
 */
export function findMatches(
  paragraphs: readonly { segments: readonly Seg[] }[],
  query: string,
  limit = 5000,
): TextMatch[] {
  const needle = fold(query);
  if (needle.length === 0) return [];
  const out: TextMatch[] = [];
  for (const pieces of paragraphs.flatMap((p) => splitAtStarts(p.segments))) {
    const { text, partsOf } = joinParagraph(pieces);
    const hay = fold(text);
    let at = hay.indexOf(needle);
    while (at >= 0) {
      const [first, ...rest] = partsOf(at, at + needle.length);
      if (first) out.push(rest.length > 0 ? { ...first, rest } : first);
      if (out.length >= limit) return out;
      at = hay.indexOf(needle, at + needle.length);
    }
  }
  return out;
}

/** 位置（発話と UTF-16 位置）から見て次（1、その位置で始まる一致を含む）・前（-1）の一致の添字。端では回る。 */
export function matchFrom(
  matches: readonly TextMatch[],
  order: readonly string[],
  point: { segmentId: string; codeUnit: number },
  direction: 1 | -1 = 1,
): number {
  if (matches.length === 0) return -1;
  const position = new Map(order.map((id, i) => [id, i] as const));
  const at = position.get(point.segmentId);
  if (at === undefined) return direction === 1 ? 0 : matches.length - 1;
  const after = (m: TextMatch) => {
    const i = position.get(m.segmentId) ?? -1;
    return i > at || (i === at && m.from >= point.codeUnit);
  };
  const next = matches.findIndex(after);
  if (direction === 1) return next >= 0 ? next : 0;
  return next < 0 ? matches.length - 1 : (next - 1 + matches.length) % matches.length;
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
