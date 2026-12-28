/**
 * 本文内の置換（Ctrl+H）。検索の一致（UTF-16 の位置）を、コアの本文編集（書記素の位置）の操作にする。
 * まとめて置換は 1 回の `CommitSegmentEdit`（1 回の元に戻す）。
 */
import type { TextOp } from "@desktop-asr/contract";
import { matchParts, type TextMatch, type TextPart } from "./findInText.ts";
import { graphemeOffsetFromCodeUnit } from "./textOffsets.ts";

/**
 * 一致を置き換える操作。発話の中では後ろの一致から並べる（前の位置がずれない）。
 * 書記素の途中にかかる一致は飛ばす。発話をまたぐ一致は、最初の部分を置き換えて残りを消す。
 */
export function replaceOps(
  segments: readonly { id: string; text: string }[],
  matches: readonly TextMatch[],
  replacement: string,
): TextOp[] {
  const texts = new Map(segments.map((s) => [s.id, s.text] as const));
  const bySegment = new Map<string, (TextPart & { text: string })[]>();
  const whole = (part: TextPart) => {
    const text = texts.get(part.segmentId);
    return (
      text !== undefined &&
      graphemeOffsetFromCodeUnit(text, part.from) !== null &&
      graphemeOffsetFromCodeUnit(text, part.to) !== null
    );
  };
  for (const match of matches) {
    const parts = matchParts(match);
    if (!parts.every(whole)) continue;
    parts.forEach((part, i) => {
      const list = bySegment.get(part.segmentId) ?? [];
      list.push({ ...part, text: i === 0 ? replacement : "" });
      bySegment.set(part.segmentId, list);
    });
  }
  const ops: TextOp[] = [];
  for (const segment of segments) {
    const list = bySegment.get(segment.id);
    const text = texts.get(segment.id);
    if (!list || text === undefined) continue;
    for (const match of [...list].sort((a, b) => b.from - a.from)) {
      const from = graphemeOffsetFromCodeUnit(text, match.from);
      const to = graphemeOffsetFromCodeUnit(text, match.to);
      if (from === null || to === null || to <= from) continue;
      const range = {
        start: { segmentId: segment.id, offset: from },
        end: { segmentId: segment.id, offset: to },
      };
      ops.push(
        match.text === ""
          ? { kind: "delete", range }
          : { kind: "replace", range, text: match.text },
      );
    }
  }
  return ops;
}

/** 置き換えると本文が空になる発話（コアが受け付けない）。 */
export function emptiedSegments(
  segments: readonly { id: string; text: string }[],
  matches: readonly TextMatch[],
  replacement: string,
): string[] {
  const blank = replacement.trim() === "";
  const removed = new Map<string, number>();
  const kept = new Set<string>();
  for (const m of matches) {
    matchParts(m).forEach((part, i) => {
      removed.set(part.segmentId, (removed.get(part.segmentId) ?? 0) + (part.to - part.from));
      if (i === 0 && !blank) kept.add(part.segmentId);
    });
  }
  return segments
    .filter((s) => removed.has(s.id) && !kept.has(s.id) && s.text.length - removed.get(s.id)! <= 0)
    .map((s) => s.id);
}
