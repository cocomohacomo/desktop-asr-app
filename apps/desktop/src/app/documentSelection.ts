import type { TextOp, TextPos, TextSpan } from "@desktop-asr/contract";
import { graphemeLength, graphemeOffsetFromCodeUnit, textLines } from "./textOffsets.ts";

/** 本文の 1 点（Segment と、その本文の UTF-16 位置）。DOM の選択から作る。 */
export interface SegmentPoint {
  segmentId: string;
  codeUnit: number;
  /** 発話の途中の段落の境目で、後ろの段落の先頭にある（無ければ前の段落の終わり。文字の位置は同じ）。 */
  after?: boolean;
}

/** 本文の選択（発話をまたいでもよい）。DOM ではなく発話と文字の位置で持つので、描き直しても戻せる。 */
export interface BodySelection {
  anchor: SegmentPoint;
  focus: SegmentPoint;
}

/** 選択の範囲。端が発話の途中の段落の境目にあるときは、後ろの段落の先頭かを持つ。 */
export interface BodySpan extends TextSpan {
  startAfter?: boolean;
  endAfter?: boolean;
}

/**
 * 文書全体の選択（Segment をまたいでよい）を、書記素オフセットの範囲にする。
 * 向きは文書順にそろえる。空の選択・書記素の途中・不明な Segment は null。
 */
export function selectionSpan(
  segments: readonly { id: string; text: string }[],
  anchor: SegmentPoint,
  focus: SegmentPoint,
): BodySpan | null {
  const index = (id: string) => segments.findIndex((s) => s.id === id);
  const toPos = (point: SegmentPoint) => {
    const i = index(point.segmentId);
    if (i < 0) return null;
    const offset = graphemeOffsetFromCodeUnit(
      segments[i]!.text,
      point.codeUnit,
    );
    return offset === null
      ? null
      : { i, segmentId: point.segmentId, offset, after: Boolean(point.after) };
  };
  const a = toPos(anchor);
  const b = toPos(focus);
  if (!a || !b) return null;
  const order = a.i - b.i || a.offset - b.offset || Number(a.after) - Number(b.after);
  if (order === 0) return null;
  const [start, end] = order < 0 ? [a, b] : [b, a];
  return {
    start: { segmentId: start.segmentId, offset: start.offset },
    end: { segmentId: end.segmentId, offset: end.offset },
    ...(start.after ? { startAfter: true } : {}),
    ...(end.after ? { endAfter: true } : {}),
  };
}

/**
 * 選択範囲を消す（text が空）か置き換える 1 操作。Segment をまたいでも 1 件にする。
 * 複数行なら改行を残し、コアが行ごとの段落にする。
 */
export function spanEditOp(range: TextSpan, text: string): TextOp {
  const lines = textLines(text).join("\n");
  return lines === ""
    ? { kind: "delete", range }
    : { kind: "replace", range, text: lines };
}

/** 発話の途中の段落の始まりを差し替える操作。 */
export function paragraphsOp(segmentId: string, starts: readonly number[]): TextOp {
  return { kind: "paragraphs", segmentId, starts: [...starts] };
}

/**
 * 範囲を text に替える操作の並び。空の範囲（キャレット）なら入れる。
 *
 * 段落の終わりと次の段落の先頭は文字の位置が同じなので、コアは段落の先頭とみなす。
 * 選んだ境目が消えるとき（前の段落の終わりから・後ろの段落の先頭まで）は印を先に外し、
 * 段落の終わりへ入れたときは印を後ろへ置き直す。
 */
export function spanEditOps(
  segments: readonly { id: string; paragraphStarts?: number[] }[],
  range: BodySpan,
  text: string,
): TextOp[] {
  const { start, end, startAfter = false, endAfter = false } = range;
  const starts = new Map(segments.map((s) => [s.id, s.paragraphStarts ?? []] as const));
  const atBreak = (at: TextPos) => starts.get(at.segmentId)?.includes(at.offset) ?? false;
  const lines = textLines(text);
  const samePlace = start.segmentId === end.segmentId && start.offset === end.offset;
  if (samePlace && startAfter === endAfter) {
    if (lines.length === 0) return [];
    const insert: TextOp = { kind: "insert", at: start, text: lines.join("\n") };
    if (startAfter || !atBreak(start)) return [insert];
    let next = start.offset;
    const heads = lines.map((line) => (next += graphemeLength(line)));
    const length = next - start.offset;
    const old = starts.get(start.segmentId) ?? [];
    return [
      insert,
      paragraphsOp(start.segmentId, [
        ...old.filter((at) => at < start.offset),
        ...heads,
        ...old.filter((at) => at > start.offset).map((at) => at + length),
      ]),
    ];
  }
  const cleared = new Set<string>();
  const clear = (at: TextPos) => {
    if (!atBreak(at)) return;
    starts.set(at.segmentId, starts.get(at.segmentId)!.filter((n) => n !== at.offset));
    cleared.add(at.segmentId);
  };
  if (!startAfter) clear(start);
  if (endAfter) clear(end);
  const marks = [...cleared].map((id) => paragraphsOp(id, starts.get(id)!));
  if (samePlace) {
    return lines.length === 0
      ? marks
      : [...marks, { kind: "insert", at: start, text: lines.join("\n") }];
  }
  return [...marks, spanEditOp({ start, end }, text)];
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
/** 発話の途中の段落の境目に置く要素（本文の文字は持たない）。 */
export const BREAK_ATTR = "data-paragraph-break";

/** 本文要素の中の文字のノードと、その直前にある段落の境目。 */
interface HostText {
  node: Text;
  breakBefore?: Element;
}

/** 本文のテキストノード（空と、話者名などの飾りは除く）。 */
function hostTextNodes(host: Element): HostText[] {
  const walker = window.document.createTreeWalker(
    host,
    NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT,
  );
  const out: HostText[] = [];
  let breakBefore: Element | undefined;
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (node instanceof Element) {
      if (node.hasAttribute(BREAK_ATTR)) breakBefore = node;
    } else if ((node as Text).length > 0 && !node.parentElement?.closest(`[${NON_TEXT_ATTR}]`)) {
      out.push(breakBefore ? { node: node as Text, breakBefore } : { node: node as Text });
      breakBefore = undefined;
    }
  }
  return out;
}

/** 段落の文字を、発話の途中から始まる段落ごとに分ける。 */
export function paragraphTexts(hosts: readonly Element[]): Text[][] {
  const out: Text[][] = [[]];
  for (const host of hosts) {
    hostTextNodes(host).forEach(({ node, breakBefore }, i) => {
      if (breakBefore && i > 0) out.push([]);
      out.at(-1)!.push(node);
    });
  }
  return out;
}

/** 本文要素の中の段落の境目（位置は UTF-16。先頭と末尾の境目は段落にならないので除く）。 */
export function hostBreaks(host: Element): { at: number; element: Element }[] {
  const out: { at: number; element: Element }[] = [];
  let at = 0;
  for (const { node, breakBefore } of hostTextNodes(host)) {
    if (breakBefore && at > 0) out.push({ at, element: breakBefore });
    at += node.length;
  }
  return out;
}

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
  const here = hostBreaks(host).find(({ at }) => at === count)?.element;
  const after = here?.parentNode
    ? boundary.comparePoint(here.parentNode, [...here.parentNode.childNodes].indexOf(here) + 1) === 0
    : false;
  return { segmentId, codeUnit: count, ...(after ? { after } : {}) };
}

/**
 * 本文要素の中の UTF-16 位置を DOM の（node, offset）に変える（`pointFromDom` の逆）。
 * 話者名など本文でない文字は数えない。範囲外なら末尾。
 * 段落の境目では前の段落の終わり、`after` なら後ろの段落の先頭にする。
 */
export function domPointIn(
  host: Element,
  codeUnit: number,
  after = false,
): { node: Node; offset: number } {
  let rest = codeUnit;
  let last: { node: Node; offset: number } = { node: host, offset: 0 };
  const texts = hostTextNodes(host);
  for (const [i, { node }] of texts.entries()) {
    const { length } = node;
    const skip = after && rest === length && texts[i + 1]?.breakBefore;
    if (rest <= length && !skip) return { node, offset: rest };
    rest -= length;
    last = { node, offset: length };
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
