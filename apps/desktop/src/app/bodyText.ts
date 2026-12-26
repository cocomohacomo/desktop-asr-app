/** 本文へ貼る・本文から写す文字の形。 */
import type { SegmentView, TextSpan } from "@desktop-asr/contract";
import type { ClipboardEvent } from "react";
import { spanText } from "./documentSelection.ts";
import { needsSpaceBetween } from "./paragraphs.ts";

/** 貼り付け・ドロップの文字を 1 行にする（欧文どうしの改行だけ空白にし、和文は詰める）。 */
export function singleLine(text: string): string {
  return text
    .split(/\r?\n/)
    .filter((line) => line !== "")
    .reduce((all, line) => all + (all && needsSpaceBetween(all, line) ? " " : "") + line, "");
}

/** 話者名の付かない本文だけの写し（このアプリの本文どうしの貼り付けに使う）。 */
export const BODY_TEXT_TYPE = "text/x-vdoc-body";

export function pastedText(event: ClipboardEvent): string {
  const data = event.clipboardData;
  return singleLine(data.getData(BODY_TEXT_TYPE) || data.getData("text/plain"));
}

/** 選んだ範囲の文字をつなげる（画面と同じく、欧文どうしの境目だけ空白を入れる）。 */
export function selectedText(segments: readonly SegmentView[], range: TextSpan): string {
  return singleLine(spanText(segments, range));
}
