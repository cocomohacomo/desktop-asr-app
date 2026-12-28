/** 本文へ貼る・本文から写す文字の形。 */
import type { SegmentView, TextSpan } from "@desktop-asr/contract";
import type { ClipboardEvent } from "react";
import { buildParagraphs, needsSpaceBetween } from "./paragraphs.ts";
import { graphemes, textLines } from "./textOffsets.ts";

/** 複数行の文字を 1 行にする（欧文どうしの改行だけ空白にし、和文は詰める）。 */
export function singleLine(text: string): string {
  return text
    .split(/\r?\n/)
    .filter((line) => line !== "")
    .reduce((all, line) => all + (all && needsSpaceBetween(all, line) ? " " : "") + line, "");
}

/** 話者名の付かない本文だけの写し（このアプリの本文どうしの貼り付けに使う）。 */
export const BODY_TEXT_TYPE = "text/x-vdoc-body";

/** 貼り付ける行（空の行は除く）。2 行目からは新しい段落になる。 */
export function pastedLines(event: ClipboardEvent): string[] {
  const data = event.clipboardData;
  return textLines(data.getData(BODY_TEXT_TYPE) || data.getData("text/plain"));
}

/**
 * 選んだ範囲の文字を、段落ごとの行にする。段落の中は画面と同じくつなげる
 * （欧文どうしの境目だけ空白を入れる）。
 */
export function selectedText(segments: readonly SegmentView[], range: TextSpan): string {
  const from = segments.findIndex((s) => s.id === range.start.segmentId);
  const to = segments.findIndex((s) => s.id === range.end.segmentId);
  if (from < 0 || to < from) return "";
  const heads = new Set(buildParagraphs(segments, new Map()).map((p) => p.id));
  const lines: string[][] = [[]];
  segments.slice(from, to + 1).forEach((segment, i) => {
    if (i > 0 && heads.has(segment.id)) lines.push([]);
    const units = graphemes(segment.text);
    let at = i === 0 ? range.start.offset : 0;
    const end = segment.id === range.end.segmentId ? range.end.offset : units.length;
    for (const start of segment.paragraphStarts ?? []) {
      if (start <= at || start >= end) continue;
      lines.at(-1)!.push(units.slice(at, start).join(""));
      lines.push([]);
      at = start;
    }
    lines.at(-1)!.push(units.slice(at, end).join(""));
  });
  return lines
    .map((parts) => singleLine(parts.join("\n")))
    .filter((line) => line !== "")
    .join("\n");
}
