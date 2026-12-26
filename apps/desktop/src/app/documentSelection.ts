import type { TextOp, TextSpan } from "@desktop-asr/contract";
import { graphemeOffsetFromCodeUnit, graphemeSlice } from "./textOffsets.ts";

/** 本文の 1 点（Segment と、その本文の UTF-16 位置）。DOM の選択から作る。 */
export interface SegmentPoint {
  segmentId: string;
  codeUnit: number;
}

/** 本文の選択（発話をまたいでもよい）。DOM ではなく発話と文字の位置で持つので、描き直しても戻せる。 */
export interface BodySelection {
  anchor: SegmentPoint;
  focus: SegmentPoint;
}

/**
 * 文書全体の選択（Segment をまたいでよい）を、書記素オフセットの TextSpan にする。
 * 向きは文書順にそろえる。空の選択・書記素の途中・不明な Segment は null。
 */
export function selectionSpan(
  segments: readonly { id: string; text: string }[],
  anchor: SegmentPoint,
  focus: SegmentPoint,
): TextSpan | null {
  const index = (id: string) => segments.findIndex((s) => s.id === id);
  const toPos = (point: SegmentPoint) => {
    const i = index(point.segmentId);
    if (i < 0) return null;
    const offset = graphemeOffsetFromCodeUnit(
      segments[i]!.text,
      point.codeUnit,
    );
    return offset === null ? null : { i, segmentId: point.segmentId, offset };
  };
  const a = toPos(anchor);
  const b = toPos(focus);
  if (!a || !b) return null;
  const [start, end] =
    a.i < b.i || (a.i === b.i && a.offset <= b.offset) ? [a, b] : [b, a];
  if (start.i === end.i && start.offset === end.offset) return null;
  return {
    start: { segmentId: start.segmentId, offset: start.offset },
    end: { segmentId: end.segmentId, offset: end.offset },
  };
}

/** 選択範囲を消す（text が空）か置き換える 1 操作。Segment をまたいでも 1 件にする。 */
export function spanEditOp(range: TextSpan, text: string): TextOp {
  const cleaned = text.replaceAll(/\r?\n/g, "");
  return cleaned === ""
    ? { kind: "delete", range }
    : { kind: "replace", range, text: cleaned };
}

/** 選択範囲に含まれる Segment の ID（文書順）。 */
export function segmentsInSpan(
  segments: readonly { id: string }[],
  range: TextSpan,
): string[] {
  const from = segments.findIndex((s) => s.id === range.start.segmentId);
  const to = segments.findIndex((s) => s.id === range.end.segmentId);
  if (from < 0 || to < from) return [];
  return segments.slice(from, to + 1).map((s) => s.id);
}

/** 本文要素の印（data 属性）。話者名など本文でない文字は data-nontext で除く。 */
export const SEGMENT_TEXT_ATTR = "data-segment-text";
export const NON_TEXT_ATTR = "data-nontext";

/**
 * DOM の選択の端（node, offset）を、本文要素の中の UTF-16 位置に変える。
 * 本文要素の外なら null。
 */
export function pointFromDom(node: Node, offset: number): SegmentPoint | null {
  const host =
    node instanceof Element
      ? node.closest(`[${SEGMENT_TEXT_ATTR}]`)
      : node.parentElement?.closest(`[${SEGMENT_TEXT_ATTR}]`);
  if (!host) return null;
  const segmentId = host.getAttribute(SEGMENT_TEXT_ATTR);
  if (!segmentId) return null;
  // 端の位置を表す Range の手前にある本文の文字数を数える。
  const boundary = window.document.createRange();
  boundary.setStart(host, 0);
  boundary.setEnd(node, offset);
  const walker = window.document.createTreeWalker(host, NodeFilter.SHOW_TEXT);
  let count = 0;
  for (let text = walker.nextNode(); text; text = walker.nextNode()) {
    if (text.parentElement?.closest(`[${NON_TEXT_ATTR}]`)) continue;
    if (!boundary.intersectsNode(text)) break;
    if (text === node) {
      count += offset;
      break;
    }
    const length = text.textContent?.length ?? 0;
    // 端が text の後ろにあれば丸ごと数える。
    const after = window.document.createRange();
    after.selectNodeContents(text);
    if (boundary.compareBoundaryPoints(Range.END_TO_END, after) >= 0) {
      count += length;
    } else {
      break;
    }
  }
  return { segmentId, codeUnit: count };
}

/** 範囲の本文（話者名などを含まない）。Segment の境目は改行にする。 */
export function spanText(
  segments: readonly { id: string; text: string }[],
  range: TextSpan,
): string {
  const fromIndex = segments.findIndex((segment) => segment.id === range.start.segmentId);
  const toIndex = segments.findIndex((segment) => segment.id === range.end.segmentId);
  if (fromIndex < 0 || toIndex < fromIndex) return "";
  return segments
    .slice(fromIndex, toIndex + 1)
    .map((segment) => {
      const from =
        segment.id === range.start.segmentId ? range.start.offset : 0;
      const to =
        segment.id === range.end.segmentId ? range.end.offset : undefined;
      return graphemeSlice(segment.text, from, to);
    })
    .join("\n");
}

/**
 * 本文要素の中の UTF-16 位置を DOM の（node, offset）に変える（`pointFromDom` の逆）。
 * 話者名など本文でない文字は数えない。範囲外なら末尾。
 */
export function domPointIn(
  host: Element,
  codeUnit: number,
): { node: Node; offset: number } {
  const walker = window.document.createTreeWalker(host, NodeFilter.SHOW_TEXT);
  let rest = codeUnit;
  let last: { node: Node; offset: number } = { node: host, offset: 0 };
  for (let text = walker.nextNode(); text; text = walker.nextNode()) {
    if (text.parentElement?.closest(`[${NON_TEXT_ATTR}]`)) continue;
    const length = text.textContent?.length ?? 0;
    if (rest <= length) return { node: text, offset: rest };
    rest -= length;
    last = { node: text, offset: length };
  }
  return last;
}

/** Shift+矢印で選択を伸ばす向きと単位（Selection.modify の引数）。矢印でなければ null。 */
export function extendStep(
  key: string,
): {
  direction: "backward" | "forward";
  granularity: "character" | "line";
} | null {
  switch (key) {
    case "ArrowLeft":
      return { direction: "backward", granularity: "character" };
    case "ArrowRight":
      return { direction: "forward", granularity: "character" };
    case "ArrowUp":
      return { direction: "backward", granularity: "line" };
    case "ArrowDown":
      return { direction: "forward", granularity: "line" };
    default:
      return null;
  }
}

/** IME の変換が始まるキー入力か（変換中の keydown は key が "Process"、keyCode が 229）。 */
export function startsComposition(event: {
  key: string;
  keyCode?: number;
}): boolean {
  return event.key === "Process" || event.keyCode === 229;
}

/**
 * 変換中は発話の分割・結合をしない。
 * 変換の始まり（Process / 229）も同じ。
 */
export function suppressesStructureEdit(input: {
  composing: boolean;
  key: string;
  keyCode?: number;
}): boolean {
  return input.composing || startsComposition(input);
}

/**
 * 折りたたまれたキャレットが本文の端にあるとき、隣の発話へ動く向き。
 * 範囲があるときは動かさない（選択を伸ばすのはブラウザ側）。
 */
export function edgeCrossingStep(
  key: string,
  collapsed: boolean,
  atStart: boolean,
  atEnd: boolean,
): -1 | 1 | null {
  if (!collapsed) return null;
  if (key === "ArrowLeft" && atStart) return -1;
  if (key === "ArrowRight" && atEnd) return 1;
  return null;
}

/** いまの選択の両端（発話と UTF-16 位置）。本文の外なら null。 */
export function selectionPoints(): BodySelection | null {
  const selection = window.getSelection();
  if (!selection?.anchorNode || !selection.focusNode) return null;
  const anchor = pointFromDom(selection.anchorNode, selection.anchorOffset);
  const focus = pointFromDom(selection.focusNode, selection.focusOffset);
  return anchor && focus ? { anchor, focus } : null;
}
