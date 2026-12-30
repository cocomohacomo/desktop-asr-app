import type { SegmentView } from "@desktop-asr/contract";
import { useRef, type RefObject } from "react";
import type { BodySelection, SegmentPoint } from "./documentSelection.ts";
import { movedOffset } from "./movedOffset.ts";

type Seg = Pick<SegmentView, "id" | "text" | "start" | "end">;

/** 発話が差し替わったときの、前と後の文書。 */
export interface Replacement {
  before: readonly Seg[];
  after: readonly Seg[];
}

/** 覚えておく差し替えの数。ダイアログやメニューを開いている間の差し替えに足りればよい。 */
const LIMIT = 16;

/** 消えた発話があれば、差し替えとして覚える。 */
export function rememberReplacement(
  list: Replacement[],
  before: readonly Seg[],
  after: readonly Seg[],
): void {
  if (before === after) return;
  const now = new Set(after.map((s) => s.id));
  if (after.length === 0 || before.every((s) => now.has(s.id))) return;
  list.push({ before, after });
  if (list.length > LIMIT) list.shift();
}

/** 消えた発話の並びと、その代わりに入った発話の並び。 */
function counterpart({ before, after }: Replacement, index: number): { old: Seg[]; now: Seg[] } {
  const kept = new Set(after.map((s) => s.id));
  const known = new Set(before.map((s) => s.id));
  let from = index;
  while (from > 0 && !kept.has(before[from - 1]!.id)) from -= 1;
  let to = index;
  while (to + 1 < before.length && !kept.has(before[to + 1]!.id)) to += 1;
  const left = from > 0 ? after.findIndex((s) => s.id === before[from - 1]!.id) : -1;
  const rightId = before[to + 1]?.id;
  const right = rightId === undefined ? after.length : after.findIndex((s) => s.id === rightId);
  const now = after.slice(left + 1, Math.max(left + 1, right)).filter((s) => !known.has(s.id));
  if (now.length > 0) return { old: before.slice(from, to + 1), now };
  // 残った発話を挟んで差し替わった（同時に話している所など）: 離れた並びもまとめて比べる。
  return {
    old: before.filter((s) => !kept.has(s.id)),
    now: after.filter((s) => !known.has(s.id)),
  };
}

/**
 * 発話ごと差し替わった後（再認識・結合・分割）の、同じ文字の所。
 * 前後の文字の並びに合わせるので、認識の結果で文字が少し変わっても、その場に残る。
 */
export function carriedPoint(change: Replacement, point: SegmentPoint, end = false): SegmentPoint | null {
  const { before, after } = change;
  if (after.some((s) => s.id === point.segmentId)) return point;
  const index = before.findIndex((s) => s.id === point.segmentId);
  if (index < 0) return null;
  const { old, now } = counterpart(change, index);
  const { start } = before[index]!;
  if (now.length === 0) {
    // 代わりが無い（消えた）: 同じ時刻の発話の先頭。後ろに無ければ最後の発話の終わり。
    const next = after.find((s) => s.end > start);
    const last = after.at(-1);
    if (next) return { segmentId: next.id, codeUnit: 0 };
    return last ? { segmentId: last.id, codeUnit: last.text.length } : null;
  }
  const at = old.findIndex((s) => s.id === point.segmentId);
  const base = old.slice(0, at).reduce((sum, s) => sum + s.text.length, 0);
  const text = (list: readonly Seg[]) => list.map((s) => s.text).join("");
  let rest = movedOffset(text(old), text(now), base + point.codeUnit, end);
  for (const [i, segment] of now.entries()) {
    const { length } = segment.text;
    // 発話の境目では、前にいた側（先頭なら後ろの発話、それ以外は前の発話の終わり）に置く。
    const stays = rest < length || (rest === length && (point.codeUnit > 0 || i === now.length - 1));
    if (stays) return { segmentId: segment.id, codeUnit: rest };
    rest -= length;
  }
  const last = now.at(-1)!;
  return { segmentId: last.id, codeUnit: last.text.length };
}

/** 覚えた差し替えを順にたどり、今の文書での選択にする。分からなければ null。 */
export function carriedSelection(
  list: readonly Replacement[],
  selection: BodySelection,
  segments: readonly Pick<Seg, "id">[],
): BodySelection | null {
  const ids = new Set(segments.map((s) => s.id));
  const same =
    selection.anchor.segmentId === selection.focus.segmentId &&
    selection.anchor.codeUnit === selection.focus.codeUnit;
  const carry = (from: SegmentPoint, end: boolean) => {
    let point: SegmentPoint | null = from;
    for (const change of list) {
      if (ids.has(point.segmentId)) return point;
      point = carriedPoint(change, point, end) ?? point;
    }
    return ids.has(point.segmentId) ? point : null;
  };
  if (ids.has(selection.anchor.segmentId) && ids.has(selection.focus.segmentId)) return selection;
  const focus = carry(selection.focus, !same);
  if (!focus) return null;
  const anchor = same ? focus : carry(selection.anchor, false);
  return { anchor: anchor ?? focus, focus };
}

/** 差し替わった後の、同じ所の発話。 */
export function carriedSegment(
  list: readonly Replacement[],
  segmentId: string,
  segments: readonly Pick<Seg, "id">[],
): string | null {
  const point = { segmentId, codeUnit: 0 };
  return carriedSelection(list, { anchor: point, focus: point }, segments)?.focus.segmentId ?? null;
}

/** 文書が届くたびに、発話の差し替えを覚える。 */
export function useReplacements(segments: readonly Seg[] | undefined): RefObject<Replacement[]> {
  const list = useRef<Replacement[]>([]);
  const seen = useRef(segments);
  if (seen.current !== segments) {
    if (seen.current && segments) rememberReplacement(list.current, seen.current, segments);
    else list.current = [];
    seen.current = segments;
  }
  return list;
}
