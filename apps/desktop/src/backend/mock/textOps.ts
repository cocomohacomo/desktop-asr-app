import type { TextOp } from "@desktop-asr/contract";

import { graphemes as graphemeClusters, textLines } from "../../app/textOffsets.ts";

/** 書記素クラスタ列として文字列を扱う（UI と同じ Intl.Segmenter）。 */
export function graphemes(text: string): string[] {
  return graphemeClusters(text);
}

export function joinGraphemes(parts: string[]): string {
  return parts.join("");
}

/** 本文と、発話の途中で新しい段落が始まる位置（書記素）。 */
export interface MarkedText {
  text: string;
  starts: number[];
  /** 段落の頭が消えて、残りの先頭の文字が新しい段落の頭になった。 */
  head: boolean;
}

interface Unit {
  text: string;
  start: boolean;
}

/** 書記素ごとに、段落の始まりの印を付ける。 */
export function markedUnits(text: string, starts: readonly number[] = []): Unit[] {
  return graphemes(text).map((part, i) => ({ text: part, start: starts.includes(i) }));
}

/** 入力の書記素。改行は 2 行目からの各行の先頭の印にする（空の行は除く）。 */
export function insertedUnits(text: string): Unit[] {
  return textLines(text).flatMap((line, n) =>
    graphemes(line).map((part, i) => ({ text: part, start: n > 0 && i === 0 })),
  );
}

export function unmarked(units: readonly Unit[]): MarkedText {
  return {
    text: joinGraphemes(units.map((unit) => unit.text)),
    starts: units.flatMap((unit, i) => (unit.start && i > 0 ? [i] : [])),
    head: units[0]?.start ?? false,
  };
}

/** [from, to) を added に替える。段落の頭から替えたら、替わった所（無ければ残り）が頭を継ぐ。 */
export function spliceUnits(
  units: readonly Unit[],
  from: number,
  to: number,
  added: readonly Unit[],
): Unit[] {
  const after = [...added, ...units.slice(to)];
  const start = units[from]?.start ?? false;
  if (start && after[0]) {
    after[0] = { ...after[0], start: true };
    // 印のある文字の前に入れたら、印は入れた文字へ移る。
    if (to === from && added.length > 0) after[added.length] = { ...units[from]!, start: false };
  }
  return [...units.slice(0, from), ...after];
}

/**
 * 単一 Segment 向けに TextOp を適用する（Mock 用の簡易実装。コアの text_edit と同じ規則）。
 * 複数 Segment にまたがる範囲は editOps の crossSegmentEdit が扱う。
 */
export function applyMarkedOps(
  text: string,
  starts: readonly number[] | undefined,
  segmentId: string,
  ops: readonly TextOp[],
): MarkedText | null {
  let units = markedUnits(text, starts);
  for (const op of ops) {
    if (op.kind === "paragraphs") {
      if (op.segmentId !== segmentId) return null;
      if (op.starts.some((at) => at <= 0 || at >= units.length)) return null;
      units = units.map((unit, i) => ({ ...unit, start: op.starts.includes(i) }));
      continue;
    }
    const range = op.kind === "insert" ? { start: op.at, end: op.at } : op.range;
    if (range.start.segmentId !== segmentId || range.end.segmentId !== segmentId) return null;
    const from = range.start.offset;
    const to = range.end.offset;
    if (from < 0 || to < from || to > units.length) return null;
    units = spliceUnits(units, from, to, op.kind === "delete" ? [] : insertedUnits(op.text));
  }
  return unmarked(units);
}

export function applyTextOps(text: string, segmentId: string, ops: TextOp[]): string | null {
  return applyMarkedOps(text, undefined, segmentId, ops)?.text ?? null;
}

/** 発話の途中の段落の始まりの項目（無ければ省く）。 */
export function startsField(starts: readonly number[]): number[] | undefined {
  return starts.length > 0 ? [...starts] : undefined;
}
