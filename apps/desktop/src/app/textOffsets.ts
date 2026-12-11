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

export function graphemeSlice(
  text: string,
  start: number,
  end?: number,
): string {
  return graphemes(text).slice(start, end).join("");
}
