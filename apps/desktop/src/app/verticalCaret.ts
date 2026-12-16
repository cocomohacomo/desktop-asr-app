import { NON_TEXT_ATTR, SEGMENT_TEXT_ATTR } from "./documentSelection.ts";

/** 上下キーで覚えておく横位置。短い行を越えても元の桁へ戻す。 */
export interface CaretGoal {
  x: number | null;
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
  if (x >= last.right) return { item: last, offset: last.offset + 1 };
  for (const glyph of glyphs) {
    if (x <= (glyph.left + glyph.right) / 2) {
      return { item: glyph, offset: glyph.offset };
    }
  }
  return { item: last, offset: last.offset + 1 };
}

export interface CaretPoint {
  node: Node;
  offset: number;
}

interface Glyph extends GlyphBox {
  node: Text;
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
  const view = host.ownerDocument.defaultView;
  const selection = view?.getSelection();
  if (!selection?.focusNode || !host.contains(selection.focusNode)) return;
  const anchor: CaretPoint | null =
    extend && selection.anchorNode
      ? { node: selection.anchorNode, offset: selection.anchorOffset }
      : null;
  const line = targetLine(host, selection.focusNode, selection.focusOffset, direction, goal);
  if (!line) return;
  if (line.host !== host) line.host.scrollIntoView({ block: "nearest" });
  placeOnGlyphs(line.host, line.glyphs, goal.x ?? 0, anchor);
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
  if (!line) return null;
  const hit = caretOnLine(line.glyphs, goal.x ?? 0);
  if (!hit) return null;
  const max = hit.item.node.length;
  return {
    node: hit.item.node,
    offset: Math.max(0, Math.min(hit.offset, max)),
  };
}

function targetLine(
  host: HTMLElement,
  focusNode: Node,
  focusOffset: number,
  direction: -1 | 1,
  goal: CaretGoal,
): { host: HTMLElement; glyphs: Glyph[] } | null {
  const groups = lineGroups(host);
  const located = locateCaret(groups, focusNode, focusOffset);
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
  return { host: hostOf(glyphs[0]) ?? hosts[target.index]!, glyphs };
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
    (node) => node.isContentEditable || node.hasAttribute("data-was-editable"),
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
  const walker = doc.createTreeWalker(host, NodeFilter.SHOW_TEXT);
  const glyphs: Glyph[] = [];
  let current = walker.nextNode();
  while (current) {
    const node = current as Text;
    current = walker.nextNode();
    if (inNonText(node) || node.length === 0) continue;
    for (let offset = 0; offset < node.length; offset += 1) {
      const range = doc.createRange();
      range.setStart(node, offset);
      range.setEnd(node, offset + 1);
      const rect = range.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) continue;
      glyphs.push({
        node,
        offset,
        left: rect.left,
        right: rect.right,
        top: rect.top,
        bottom: rect.bottom,
      });
    }
  }
  return glyphs;
}

function locateCaret(
  groups: readonly { glyphs: Glyph[] }[],
  node: Node,
  offset: number,
): { index: number; x: number } | null {
  for (let index = 0; index < groups.length; index += 1) {
    for (const glyph of groups[index]!.glyphs) {
      if (glyph.node !== node) continue;
      if (glyph.offset === offset) return { index, x: glyph.left };
      if (glyph.offset + 1 === offset) return { index, x: glyph.right };
    }
  }
  return null;
}

function placeOnGlyphs(
  host: HTMLElement,
  glyphs: readonly Glyph[],
  x: number,
  anchor: CaretPoint | null,
): void {
  const hit = caretOnLine(glyphs, x);
  // 行が複数の発話にまたがるときは、当たった文字の発話へ置く。
  const owner = (hit && hostOf(hit.item)) ?? host;
  owner.focus({ preventScroll: true });
  if (!hit) {
    placeEdge(owner, "end");
    return;
  }
  const doc = host.ownerDocument;
  const range = doc.createRange();
  const max = hit.item.node.length;
  range.setStart(hit.item.node, Math.max(0, Math.min(hit.offset, max)));
  range.collapse(true);
  applyCaret(doc, range, anchor);
}

function inNonText(node: Node): boolean {
  const el = node instanceof Element ? node : node.parentElement;
  return Boolean(el?.closest(`[${NON_TEXT_ATTR}]`));
}

function applyCaret(doc: Document, range: Range, anchor: CaretPoint | null): void {
  const selection = doc.defaultView?.getSelection();
  if (!selection) return;
  if (anchor?.node.isConnected) {
    selection.setBaseAndExtent(
      anchor.node,
      anchor.offset,
      range.startContainer,
      range.startOffset,
    );
  } else {
    selection.removeAllRanges();
    selection.addRange(range);
  }
  const target =
    range.startContainer instanceof Element
      ? range.startContainer
      : range.startContainer.parentElement;
  target?.scrollIntoView({ block: "nearest", inline: "nearest" });
}

function placeEdge(host: HTMLElement, at: "start" | "end"): void {
  const selection = host.ownerDocument.defaultView?.getSelection();
  if (!selection) return;
  const range = host.ownerDocument.createRange();
  range.selectNodeContents(host);
  range.collapse(at === "start");
  host.focus({ preventScroll: true });
  selection.removeAllRanges();
  selection.addRange(range);
}
