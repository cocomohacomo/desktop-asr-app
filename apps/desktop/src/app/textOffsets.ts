/**
 * The editor's canonical text offset unit is an extended grapheme cluster.
 * DOM textarea selection offsets are UTF-16 code units, so they must be
 * translated at the boundary instead of being sent to the document contract.
 */
const graphemeSegmenter = new Intl.Segmenter("ja", {
  granularity: "grapheme",
});

export function graphemes(text: string): string[] {
  return Array.from(graphemeSegmenter.segment(text), (part) => part.segment);
}

export function graphemeLength(text: string): number {
  let length = 0;
  for (const _part of graphemeSegmenter.segment(text)) length += 1;
  return length;
}

/**
 * Converts a DOM UTF-16 offset to a grapheme offset.
 * Returns null when the DOM offset falls inside a grapheme cluster. Callers
 * must not split or mutate the document at such a position.
 */
export function graphemeOffsetFromCodeUnit(
  text: string,
  codeUnitOffset: number,
): number | null {
  const offset = Math.max(0, Math.min(text.length, Math.trunc(codeUnitOffset)));
  let graphemeOffset = 0;
  for (const part of graphemeSegmenter.segment(text)) {
    if (offset === part.index) return graphemeOffset;
    const end = part.index + part.segment.length;
    if (offset > part.index && offset < end) return null;
    graphemeOffset += 1;
    if (offset === end) return graphemeOffset;
  }
  return offset === text.length ? graphemeOffset : null;
}

/**
 * Converts a collapsed DOM selection to the canonical grapheme caret offset.
 * A range selection is not a caret and must not be used for span-at-caret
 * operations. Returns null for a UTF-16 position inside a grapheme cluster.
 */
export function graphemeCaretOffset(
  text: string,
  selectionStart: number,
  selectionEnd: number,
): number | null {
  if (selectionStart !== selectionEnd) return null;
  return graphemeOffsetFromCodeUnit(text, selectionStart);
}

/** `offset` の次の文字（書記素）の境目（UTF-16）。文字の途中なら、その文字の終わり。 */
export function nextBoundary(text: string, offset: number): number {
  const part = graphemeSegmenter.segment(text).containing(offset);
  return part ? part.index + part.segment.length : text.length;
}

/** `offset` の前の文字（書記素）の境目（UTF-16）。文字の途中なら、その文字の始まり。 */
export function previousBoundary(text: string, offset: number): number {
  return offset > 0 ? (graphemeSegmenter.segment(text).containing(offset - 1)?.index ?? 0) : 0;
}

export function graphemeSlice(
  text: string,
  start: number,
  end?: number,
): string {
  return graphemes(text).slice(start, end).join("");
}

/** 改行で行に分け、空の行を除く（複数行なら空白だけの行も除く）。コアの `text::lines` と同じ。 */
export function textLines(text: string): string[] {
  const lines = text.split(/[\r\n\u0085\u2028\u2029]/).filter((line) => line !== "");
  return lines.length < 2 ? lines : lines.filter((line) => line.trim() !== "");
}

/** 書記素の位置を UTF-16 位置に変える。 */
export function codeUnitFromGrapheme(text: string, offset: number): number {
  return graphemeSlice(text, 0, offset).length;
}
