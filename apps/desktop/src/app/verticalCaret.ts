import { revealCaret } from "./bodyCaret.ts";
import {
  BREAK_ATTR,
  NON_TEXT_ATTR,
  SEGMENT_TEXT_ATTR,
  pointFromDom,
} from "./documentSelection.ts";
import { graphemes } from "./textOffsets.ts";

/** 上下キーで覚えておく横位置。短い行を越えても元の桁へ戻す。 */
export interface CaretGoal {
  x: number | null;
  /** 折り返しの行の終わりに置いた位置。次の行の先頭と同じ文字の位置なので、見分けるために覚える。 */
  lineEnd?: CaretPoint | null;
}

export interface LineRect {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

interface Box {
  top: number;
  right: number;
  bottom: number;
  left: number;
  width: number;
  height: number;
}

export interface GlyphBox {
  offset: number;
  /** 文字の長さ（UTF-16。既定 1）。 */
  length?: number;
  left: number;
  right: number;
  top: number;
  bottom: number;
}

/** 同じ行に並んだ断片を、1 つの行箱にまとめる。 */
export function mergeLineRects(rects: readonly Box[]): LineRect[] {
  const lines: LineRect[] = [];
  for (const rect of rects) {
    if (rect.width <= 0 || rect.height <= 0) continue;
    const last = lines.at(-1);
    const lastHeight = last ? last.bottom - last.top : 0;
    if (
      last &&
      Math.abs(rect.top - last.top) < Math.min(rect.height, lastHeight) * 0.6
    ) {
      last.left = Math.min(last.left, rect.left);
      last.right = Math.max(last.right, rect.right);
      last.top = Math.min(last.top, rect.top);
      last.bottom = Math.max(last.bottom, rect.bottom);
    } else {
      lines.push({
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
        left: rect.left,
      });
    }
  }
  return lines;
}

/** キャレットに一番近い行。 */
export function lineIndexAt(lines: readonly LineRect[], top: number): number {
  let best = 0;
  let bestDist = Number.POSITIVE_INFINITY;
  lines.forEach((line, index) => {
    const dist = Math.abs(line.top - top);
    if (dist < bestDist) {
      best = index;
      bestDist = dist;
    }
  });
  return best;
}

/**
 * 行の中で、横位置 x に一番近い文字境界。
 * 行より左なら先頭、右なら末尾。
 */
export function caretOnLine<T extends GlyphBox>(
  glyphs: readonly T[],
  x: number,
): { item: T; offset: number } | null {
  if (glyphs.length === 0) return null;
  const first = glyphs[0]!;
  if (x <= first.left) return { item: first, offset: first.offset };
  const last = glyphs[glyphs.length - 1]!;
  if (x >= last.right) return { item: last, offset: last.offset + (last.length ?? 1) };
  for (const glyph of glyphs) {
    if (x <= (glyph.left + glyph.right) / 2) {
      return { item: glyph, offset: glyph.offset };
    }
  }
  return { item: last, offset: last.offset + (last.length ?? 1) };
}

export interface CaretPoint {
  node: Node;
  offset: number;
}

interface Glyph extends GlyphBox {
  node: Text;
  length: number;
  /** 発話の中の位置（UTF-16）。 */
  at: number;
  /** すぐ前に、発話の途中の段落の境目がある。 */
  breakBefore: boolean;
}

interface LineTarget {
  glyphs: Glyph[];
  /** 行の最後の文字の後で折り返して、同じ発話が次の行へ続く。 */
  wraps: boolean;
}

/**
 * 上下キーを、行の同じ横位置へ動かす。
 * 段落の中では発話が同じ行に並ぶので、発話ではなく見た目の行で動かす。
 * 文書の端では動かさない（行頭・行末へ飛ばさない）。
 */
export function moveCaretVertically(
  host: HTMLElement,
  direction: -1 | 1,
  extend: boolean,
  goal: CaretGoal,
): void {
  const selection = host.ownerDocument.getSelection();
  if (!selection?.focusNode || !host.contains(selection.focusNode)) return;
  if (!extend && !selection.isCollapsed) {
    // 範囲があれば、動く向きの端から動かす。
    if (direction < 0) selection.collapseToStart();
    else selection.collapseToEnd();
  }
  const { focusNode, focusOffset } = selection;
  if (!focusNode) return;
  const anchor: CaretPoint | null =
    extend && selection.anchorNode
      ? { node: selection.anchorNode, offset: selection.anchorOffset }
      : null;
  const line = targetLine(host, focusNode, focusOffset, direction, goal);
  if (!line) return;
  placeOnGlyphs(host, line, goal, anchor);
  const body = host.closest<HTMLElement>("[data-transcript-body]");
  if (body) revealCaret(body);
}

/**
 * 上下キーの行き先（文字境界）。キャレットを動かさずに求める。
 * 発話をまたぐ選択（本文側の選択）を上下に伸ばすときに使う。
 */
export function verticalTarget(
  host: HTMLElement,
  focusNode: Node,
  focusOffset: number,
  direction: -1 | 1,
  goal: CaretGoal,
): CaretPoint | null {
  const line = targetLine(host, focusNode, focusOffset, direction, goal);
  const hit = line && caretOnLine(line.glyphs, goal.x ?? 0);
  if (!hit) return null;
  const point = { node: hit.item.node, offset: hit.offset };
  goal.lineEnd = line.wraps && isEndOf(line, hit) ? point : null;
  return point;
}

const isEndOf = (line: LineTarget, hit: { item: Glyph; offset: number }) =>
  hit.item === line.glyphs.at(-1) && hit.offset > hit.item.offset;

function targetLine(
  host: HTMLElement,
  focusNode: Node,
  focusOffset: number,
  direction: -1 | 1,
  goal: CaretGoal,
): LineTarget | null {
  const groups = lineGroups(host);
  const located = locateCaret(groups, host, { node: focusNode, offset: focusOffset }, goal);
  if (goal.x == null) goal.x = located?.x ?? host.getBoundingClientRect().left;
  const hosts = segmentHosts(host);
  const own = hosts.indexOf(host);
  if (own < 0) return null;
  // 段落の中では発話が同じ行に並ぶので、発話ではなく見た目の行で動かす。
  const current = located ? groups[located.index] : undefined;
  const currentTop = current
    ? current.glyphs[0]!.top
    : host.getBoundingClientRect().top;
  const cache = new Map<HTMLElement, { glyphs: Glyph[] }[]>([[host, groups]]);
  const groupsOf = (el: HTMLElement) => {
    let found = cache.get(el);
    if (!found) {
      found = lineGroups(el);
      cache.set(el, found);
    }
    return found;
  };
  const beyond = (top: number, height: number) =>
    direction > 0
      ? top > currentTop + height * 0.6
      : top < currentTop - height * 0.6;
  let target: { top: number; height: number; index: number } | null = null;
  for (
    let index = own;
    index >= 0 && index < hosts.length && !target;
    index += direction
  ) {
    const list = groupsOf(hosts[index]!);
    const ordered = direction > 0 ? list : [...list].reverse();
    for (const group of ordered) {
      const glyph = group.glyphs[0]!;
      const height = glyph.bottom - glyph.top;
      if (beyond(glyph.top, height)) {
        target = { top: glyph.top, height, index };
        break;
      }
    }
  }
  if (!target) return null;
  const onLine = (glyph: Glyph) =>
    Math.abs(glyph.top - target.top) < target.height * 0.6;
  const glyphs: Glyph[] = [];
  const collect = (index: number) => {
    const el = hosts[index];
    if (!el) return false;
    const hit = groupsOf(el).find((group) => onLine(group.glyphs[0]!));
    if (!hit) return false;
    glyphs.push(...hit.glyphs);
    return true;
  };
  collect(target.index);
  for (let index = target.index - 1; collect(index); index -= 1);
  for (let index = target.index + 1; collect(index); index += 1);
  glyphs.sort((a, b) => a.left - b.left);
  const last = glyphs.at(-1)!;
  const next = groupsOf(hostOf(last) ?? host)
    .flatMap((group) => group.glyphs)
    .find((glyph) => glyph.at >= last.at + last.length);
  return { glyphs, wraps: Boolean(next && !next.breakBefore) };
}

function hostOf(glyph: Glyph | undefined): HTMLElement | null {
  return (
    glyph?.node.parentElement?.closest<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`) ??
    null
  );
}

function segmentHosts(host: HTMLElement): HTMLElement[] {
  const root = host.closest("section") ?? host.ownerDocument.body;
  // 発話をまたぐ選択の間は一時的に編集不可（data-was-editable）になっている。
  return [...root.querySelectorAll<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`)].filter(
    // isContentEditable は読むたびに全体の見た目の計算を確かめるので、長い文書では属性で見る。
    (node) => node.getAttribute("contenteditable") === "true" || node.hasAttribute("data-was-editable"),
  );
}

function lineGroups(host: HTMLElement): { glyphs: Glyph[] }[] {
  const glyphs = collectGlyphs(host);
  const groups: { glyphs: Glyph[] }[] = [];
  for (const glyph of glyphs) {
    const last = groups.at(-1);
    const lastGlyph = last?.glyphs.at(-1);
    const height = glyph.bottom - glyph.top;
    if (last && lastGlyph && Math.abs(glyph.top - lastGlyph.top) < height * 0.6) {
      last.glyphs.push(glyph);
    } else {
      groups.push({ glyphs: [glyph] });
    }
  }
  return groups;
}

function collectGlyphs(host: HTMLElement): Glyph[] {
  const doc = host.ownerDocument;
  const walker = doc.createTreeWalker(host, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
  const glyphs: Glyph[] = [];
  const range = doc.createRange();
  let at = 0;
  let breakBefore = false;
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (node instanceof Element) {
      if (node.hasAttribute(BREAK_ATTR)) breakBefore = true;
      continue;
    }
    if (!(node instanceof Text) || inNonText(node)) continue;
    let offset = 0;
    for (const { length } of graphemes(node.data)) {
      range.setStart(node, offset);
      range.setEnd(node, offset + length);
      const rects = range.getClientRects();
      const rect = rects[rects.length - 1];
      if (rect && rect.width > 0 && rect.height > 0) {
        const { left, right, top, bottom } = rect;
        glyphs.push({ node, offset, length, at: at + offset, breakBefore, left, right, top, bottom });
        breakBefore = false;
      }
      offset += length;
    }
    at += node.length;
  }
  return glyphs;
}

/** キャレットのある行と横位置。文字の間に見えない文字（行末の空白など）があれば、近い文字で決める。 */
function locateCaret(
  groups: readonly { glyphs: Glyph[] }[],
  host: HTMLElement,
  caret: CaretPoint,
  goal: CaretGoal,
): { index: number; x: number } | null {
  const point = pointFromDom(caret.node, caret.offset);
  if (!point) return null;
  let before: { index: number; glyph: Glyph } | null = null;
  let after: { index: number; glyph: Glyph } | null = null;
  groups.forEach(({ glyphs }, index) => {
    for (const glyph of glyphs) {
      if (glyph.at < point.codeUnit) before = { index, glyph };
      else after ??= { index, glyph };
    }
  });
  const left = before as { index: number; glyph: Glyph } | null;
  const right = after as { index: number; glyph: Glyph } | null;
  const atEnd =
    left &&
    (!right ||
      (left.index !== right.index &&
        (right.glyph.breakBefore ? !point.after : showsAtLineEnd(host, caret, left.glyph, goal))));
  if (atEnd) return { index: left.index, x: left.glyph.right };
  return right && { index: right.index, x: right.glyph.left };
}

/**
 * 折り返しの所のキャレットが、前の行の終わりに出ているか（次の行の先頭と同じ文字の位置）。
 * End キーやクリックで置いたときの見え方は、行の終わりまで伸ばしてみて動かなければ分かる。
 */
function showsAtLineEnd(
  host: HTMLElement,
  caret: CaretPoint,
  last: Glyph,
  goal: CaretGoal,
): boolean {
  const { lineEnd } = goal;
  if (goal.x !== null && lineEnd?.node === caret.node && lineEnd.offset === caret.offset) return true;
  const selection = host.ownerDocument.getSelection();
  if (!host.isContentEditable || !selection?.anchorNode || !selection.focusNode) return false;
  const { anchorNode, anchorOffset, isCollapsed } = selection;
  const place = () => {
    const now = pointFromDom(selection.focusNode!, selection.focusOffset);
    return now && `${now.segmentId}:${now.codeUnit}`;
  };
  const from = place();
  selection.modify("extend", "forward", "lineboundary");
  const stays = place() === from;
  // 見え方ごと元に戻す（動く先が無ければ、このまま残る）。
  if (!stays) {
    selection.setBaseAndExtent(anchorNode, anchorOffset, caret.node, caret.offset);
  } else if (isCollapsed) {
    selection.collapse(last.node, last.offset);
    selection.modify("move", "forward", "lineboundary");
  }
  return stays;
}

function placeOnGlyphs(
  host: HTMLElement,
  line: LineTarget,
  goal: CaretGoal,
  anchor: CaretPoint | null,
): void {
  const hit = caretOnLine(line.glyphs, goal.x ?? 0);
  const selection = host.ownerDocument.getSelection();
  if (!hit || !selection) return;
  // 行が複数の発話にまたがるときは、当たった文字の発話へ置く。
  (hostOf(hit.item) ?? host).focus({ preventScroll: true });
  // 折り返しの行の終わりは、そのまま置くと次の行の先頭に出る。最後の文字の前から行の端へ送る。
  const wrapped = line.wraps && isEndOf(line, hit);
  const { node } = hit.item;
  const offset = wrapped ? hit.item.offset : hit.offset;
  if (anchor?.node.isConnected) {
    selection.setBaseAndExtent(anchor.node, anchor.offset, node, offset);
  } else {
    selection.collapse(node, offset);
  }
  if (wrapped) selection.modify(anchor ? "extend" : "move", "forward", "lineboundary");
  goal.lineEnd = wrapped ? { node, offset: hit.offset } : null;
}

function inNonText(node: Node): boolean {
  return Boolean(node.parentElement?.closest(`[${NON_TEXT_ATTR}]`));
}
