import type { TextOp } from "@desktop-asr/contract";

import { graphemes as graphemeClusters } from "../../app/textOffsets.ts";

/** 書記素クラスタ列として文字列を扱う（UI と同じ Intl.Segmenter）。 */
export function graphemes(text: string): string[] {
  return graphemeClusters(text);
}

export function joinGraphemes(parts: string[]): string {
  return parts.join("");
}

/**
 * 単一 Segment 向けに TextOp を適用する（Mock 用の簡易実装）。
 * 複数 Segment にまたがる範囲は editOps の crossSegmentEdit が扱う。
 */
export function applyTextOps(
  text: string,
  segmentId: string,
  ops: TextOp[],
): string | null {
  let parts = graphemes(text);
  for (const op of ops) {
    if (op.kind === "insert") {
      if (op.at.segmentId !== segmentId) return null;
      if (op.at.offset < 0 || op.at.offset > parts.length) return null;
      if (op.text.includes("\n")) return null;
      const insert = graphemes(op.text);
      parts = [
        ...parts.slice(0, op.at.offset),
        ...insert,
        ...parts.slice(op.at.offset),
      ];
    } else if (op.kind === "delete") {
      if (
        op.range.start.segmentId !== segmentId ||
        op.range.end.segmentId !== segmentId
      ) {
        return null;
      }
      const from = op.range.start.offset;
      const to = op.range.end.offset;
      if (from < 0 || to < from || to > parts.length) return null;
      parts = [...parts.slice(0, from), ...parts.slice(to)];
    } else {
      if (
        op.range.start.segmentId !== segmentId ||
        op.range.end.segmentId !== segmentId
      ) {
        return null;
      }
      const from = op.range.start.offset;
      const to = op.range.end.offset;
      if (from < 0 || to < from || to > parts.length) return null;
      if (op.text.includes("\n")) return null;
      parts = [
        ...parts.slice(0, from),
        ...graphemes(op.text),
        ...parts.slice(to),
      ];
    }
  }
  return joinGraphemes(parts);
}
