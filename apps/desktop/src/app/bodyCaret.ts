import { NON_TEXT_ATTR, SEGMENT_TEXT_ATTR, domPointIn } from "./documentSelection.ts";

/**
 * 本文のキャレットの移動（Home/End・Ctrl+矢印・PageUp/Down など）。
 * 発話ごとに編集欄が分かれているので、ブラウザ任せでは発話の端で止まる。
 * ここでは段落・文書を 1 つの文章として動かす。
 */
export type CaretMove =
  | "lineStart"
  | "lineEnd"
  | "docStart"
  | "docEnd"
  | "wordLeft"
  | "wordRight"
  | "pageUp"
  | "pageDown";

export interface DomPoint {
  node: Node;
  offset: number;
}

export function elementOf(node: Node | null): Element | null {
  return node instanceof Element ? node : (node?.parentElement ?? null);
}

/** その位置を含む発話の本文要素。 */
export function hostOf(node: Node | null): HTMLElement | null {
  return elementOf(node)?.closest<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`) ?? null;
}

export function inNonText(node: Node): boolean {
  return Boolean(elementOf(node)?.closest(`[${NON_TEXT_ATTR}]`));
}

export function segmentHosts(root: ParentNode): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`)];
}

/** 要素の中の、話者名などの飾りを除いた本文のテキストノード（空は除く）。 */
export function hostTexts(root: Node): Text[] {
  const walker = root.ownerDocument!.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const out: Text[] = [];
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    if ((n as Text).length > 0 && !inNonText(n)) out.push(n as Text);
  }
  return out;
}

/** 本文要素から、話者名など本文でない文字を除いた文字列。 */
export function editablePlainText(host: HTMLElement): string {
  return hostTexts(host)
    .map((node) => node.data)
    .join("")
    .replaceAll(/\r?\n/g, "");
}

/** 本文の UTF-16 位置に、折りたたんだキャレットを置く。 */
export function placeCaretAt(host: HTMLElement, codeUnit: number): void {
  const selection = host.ownerDocument.getSelection();
  if (!selection) return;
  const point = domPointIn(host, codeUnit);
  host.focus({ preventScroll: true });
  selection.collapse(point.node, point.offset);
}

export function placeCaret(host: HTMLElement, at: "start" | "end"): void {
  placeCaretAt(host, at === "start" ? 0 : editablePlainText(host).length);
}

/** 語の境目（空白は飛ばす）。`direction` の向きで `at` の次の位置。端に着いていれば null。 */
export function wordBoundary(text: string, at: number, direction: -1 | 1): number | null {
  if (direction > 0 ? at >= text.length : at <= 0) return null;
  const starts: number[] = [];
  for (const part of new Intl.Segmenter("ja", { granularity: "word" }).segment(text)) {
    if (part.segment.trim() !== "") starts.push(part.index);
  }
  if (direction > 0) return starts.find((i) => i > at) ?? text.length;
  return starts.findLast((i) => i < at) ?? 0;
}

/** キャレット（折りたたんだ選択）の画面上の位置。 */
function caretRect(selection: Selection): DOMRect | null {
  if (selection.rangeCount === 0) return null;
  const range = selection.getRangeAt(0);
  const rects = range.getClientRects();
  const rect = rects[rects.length - 1] ?? range.getBoundingClientRect();
  if (rect.height > 0) return rect;
  return hostOf(selection.focusNode)?.getBoundingClientRect() ?? null;
}

/** 画面上の位置にある文字境界（Chromium は caretRangeFromPoint）。 */
function rawPointAt(doc: Document, x: number, y: number): DomPoint | null {
  const position = (
    doc as Document & {
      caretPositionFromPoint?: (
        x: number,
        y: number,
      ) => { offsetNode: Node; offset: number } | null;
    }
  ).caretPositionFromPoint?.(x, y);
  if (position) return { node: position.offsetNode, offset: position.offset };
  const range = doc.caretRangeFromPoint?.(x, y);
  return range ? { node: range.startContainer, offset: range.startOffset } : null;
}

/** 画面上の位置に近い本文の文字境界。余白・話者名・段落の間なら、近くの行で探す。 */
export function textPointNear(body: HTMLElement, x: number, y: number): DomPoint | null {
  const box = body.getBoundingClientRect();
  const cy = Math.min(Math.max(y, box.top + 4), box.bottom - 4);
  for (const dy of [0, -10, 10, -20, 20, -32, 32]) {
    const row = Math.min(Math.max(cy + dy, box.top + 1), box.bottom - 1);
    const paragraph = [...body.querySelectorAll<HTMLElement>("[data-paragraph]")].find(
      (el) => {
        const r = el.getBoundingClientRect();
        return r.top <= row && row <= r.bottom;
      },
    );
    const first = paragraph?.querySelector<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`);
    const column = first?.closest("[data-segment]")?.parentElement?.getBoundingClientRect();
    if (!column) continue;
    const cx = Math.min(Math.max(x, column.left + 1), column.right - 1);
    const point = rawPointAt(body.ownerDocument, cx, row);
    if (point && !inNonText(point.node) && body.contains(point.node) && hostOf(point.node)) {
      return point;
    }
  }
  return null;
}

/** 段落の中の隣の発話。段落の端なら null。 */
function siblingHost(host: HTMLElement, direction: -1 | 1): HTMLElement | null {
  const paragraph = host.closest("[data-paragraph]");
  if (!paragraph) return null;
  const hosts = segmentHosts(paragraph);
  return hosts[hosts.indexOf(host) + direction] ?? null;
}

/** 端の文字の上端。同じ行に続いているかを比べる。 */
function edgeTop(host: HTMLElement, at: "start" | "end"): number | null {
  const texts = hostTexts(host);
  const node = at === "start" ? texts[0] : texts.at(-1);
  if (!node) return null;
  const range = host.ownerDocument.createRange();
  const from = at === "start" ? 0 : node.length - 1;
  range.setStart(node, from);
  range.setEnd(node, from + 1);
  const rects = range.getClientRects();
  return rects[0]?.top ?? null;
}

/** 折り返しの行の端へ。発話が同じ行に続いていれば、隣の発話へ進む。 */
function toLineEdge(host: HTMLElement, selection: Selection, direction: -1 | 1): void {
  let current = host;
  for (;;) {
    selection.modify("move", direction > 0 ? "forward" : "backward", "lineboundary");
    const range = current.ownerDocument.createRange();
    range.selectNodeContents(current);
    if (selection.focusNode && current.contains(selection.focusNode)) {
      if (direction > 0) range.setStart(selection.focusNode, selection.focusOffset);
      else range.setEnd(selection.focusNode, selection.focusOffset);
    }
    if (range.toString() !== "") return;
    const next = siblingHost(current, direction);
    if (!next?.isContentEditable) return;
    const mine = edgeTop(current, direction > 0 ? "end" : "start");
    const theirs = edgeTop(next, direction > 0 ? "start" : "end");
    if (mine !== null && theirs !== null && Math.abs(mine - theirs) > 4) return;
    placeCaret(next, direction > 0 ? "start" : "end");
    current = next;
  }
}

function toWord(host: HTMLElement, selection: Selection, direction: -1 | 1): void {
  const paragraph = host.closest<HTMLElement>("[data-paragraph]");
  if (!paragraph || !selection.focusNode) return;
  const hosts = segmentHosts(paragraph);
  const texts = hosts.map(editablePlainText);
  const starts: number[] = [];
  let total = 0;
  for (const text of texts) {
    starts.push(total);
    total += text.length;
  }
  const own = hosts.indexOf(host);
  const before = host.ownerDocument.createRange();
  before.setStart(host, 0);
  before.setEnd(selection.focusNode, selection.focusOffset);
  const inside = [...before.cloneContents().childNodes];
  const fragment = host.ownerDocument.createElement("span");
  fragment.append(...inside);
  const at = starts[own]! + editablePlainText(fragment).length;
  const next = wordBoundary(texts.join(""), at, direction);
  if (next === null) {
    const sibling =
      direction > 0 ? paragraph.nextElementSibling : paragraph.previousElementSibling;
    const near = sibling ? segmentHosts(sibling) : [];
    const target = direction > 0 ? near[0] : near.at(-1);
    if (target?.isContentEditable) placeCaret(target, direction > 0 ? "start" : "end");
    return;
  }
  // 境目は、進む向きの側の発話の端に置く（続けて押しても止まらない）。
  let index = 0;
  while (
    index < hosts.length - 1 &&
    (direction > 0 ? next > starts[index + 1]! : next >= starts[index + 1]!)
  ) {
    index += 1;
  }
  const target = hosts[index]!;
  if (target.isContentEditable) placeCaretAt(target, next - starts[index]!);
}

function toPage(
  body: HTMLElement,
  selection: Selection,
  direction: -1 | 1,
  goal: { x: number | null },
): void {
  const rect = caretRect(selection);
  if (!rect) return;
  const box = body.getBoundingClientRect();
  goal.x ??= rect.left;
  const step = Math.max(rect.height, body.clientHeight - rect.height * 2);
  const before = body.scrollTop;
  body.scrollTop = before + step * direction;
  const moved = Math.abs(body.scrollTop - before);
  // 端まで来ていたら、文書の端へ。
  if (moved < 2) {
    toDocumentEdge(body, direction);
    return;
  }
  const y = Math.min(Math.max(rect.top, box.top), box.bottom - rect.height) + rect.height / 2;
  const point = textPointNear(body, goal.x, y);
  const host = point && hostOf(point.node);
  if (!point || !host?.isContentEditable) return;
  host.focus({ preventScroll: true });
  selection.collapse(point.node, point.offset);
}

function toDocumentEdge(body: HTMLElement, direction: -1 | 1): void {
  const hosts = segmentHosts(body).filter((host) => host.isContentEditable);
  const target = direction > 0 ? hosts.at(-1) : hosts[0];
  if (!target) return;
  placeCaret(target, direction > 0 ? "end" : "start");
  body.scrollTop = direction > 0 ? body.scrollHeight : 0;
}

/** 選択の動く端からキャレットを動かす（折りたたんだ選択になる）。 */
export function moveCaret(
  body: HTMLElement,
  move: CaretMove,
  goal: { x: number | null },
): void {
  const selection = body.ownerDocument.getSelection();
  const host = hostOf(selection?.focusNode ?? null);
  if (!selection?.focusNode || !host) return;
  const { focusNode, focusOffset } = selection;
  host.focus({ preventScroll: true });
  selection.collapse(focusNode, focusOffset);
  if (move === "pageUp" || move === "pageDown") {
    toPage(body, selection, move === "pageUp" ? -1 : 1, goal);
    return;
  }
  goal.x = null;
  if (move === "docStart" || move === "docEnd") {
    toDocumentEdge(body, move === "docStart" ? -1 : 1);
    return;
  }
  if (move === "lineStart" || move === "lineEnd") {
    toLineEdge(host, selection, move === "lineStart" ? -1 : 1);
  } else {
    toWord(host, selection, move === "wordLeft" ? -1 : 1);
  }
  revealCaret(body);
}

/** キャレットが表示範囲の外なら、見える所まで送る。 */
export function revealCaret(body: HTMLElement, center = false): void {
  const selection = body.ownerDocument.getSelection();
  const rect = selection && caretRect(selection);
  if (!rect) return;
  const box = body.getBoundingClientRect();
  if (rect.top >= box.top && rect.bottom <= box.bottom) return;
  const target = center
    ? box.top + (box.height - rect.height) / 2
    : rect.top < box.top
      ? box.top + rect.height
      : box.bottom - rect.height * 2;
  body.scrollTop += rect.top - target;
}
