import type { SegmentView, TextOp } from "@desktop-asr/contract";
import { paragraphsOp } from "./documentSelection.ts";
import { graphemes } from "./textOffsets.ts";

/**
 * 1 つの Segment の確定前本文 `before` と下書き `after` から、最小の TextOp を作る。
 *
 * 全文置換は文字ごとの時刻・話者を失わせるため使わない（UX-04）。共通の先頭・末尾の
 * 書記素を除いた中央だけを insert / delete / replace にする。変化が無ければ空配列。
 * 改行は本文に入らないので除く。
 */
export function minimalSegmentOps(
  segmentId: string,
  before: string,
  after: string,
): TextOp[] {
  const a = graphemes(before);
  const b = graphemes(after.replaceAll(/\r?\n/g, ""));
  let prefix = 0;
  while (prefix < a.length && prefix < b.length && a[prefix] === b[prefix]) {
    prefix += 1;
  }
  let suffix = 0;
  while (
    suffix < a.length - prefix &&
    suffix < b.length - prefix &&
    a[a.length - 1 - suffix] === b[b.length - 1 - suffix]
  ) {
    suffix += 1;
  }
  const removedEnd = a.length - suffix;
  const added = b.slice(prefix, b.length - suffix).join("");
  const start = { segmentId, offset: prefix };
  const end = { segmentId, offset: removedEnd };
  if (removedEnd === prefix && added === "") return [];
  if (removedEnd === prefix) return [{ kind: "insert", at: start, text: added }];
  if (added === "") return [{ kind: "delete", range: { start, end } }];
  return [{ kind: "replace", range: { start, end }, text: added }];
}

/** 下書き（本文と、発話の途中の段落の始まり）を文書に入れる操作。変わっていなければ空。 */
export function draftOps(
  segment: Pick<SegmentView, "id" | "text" | "paragraphStarts">,
  text: string,
  starts: readonly number[],
): TextOp[] {
  const ops = minimalSegmentOps(segment.id, segment.text, text);
  const old = segment.paragraphStarts ?? [];
  if (text === "" || (old.length === 0 && starts.length === 0)) return ops;
  if (ops.length === 0 && old.join() === starts.join()) return ops;
  // 本文の差分だけでは、段落の終わりに打ったか次の段落の先頭に打ったかが決まらない。
  return [...ops, paragraphsOp(segment.id, starts)];
}
