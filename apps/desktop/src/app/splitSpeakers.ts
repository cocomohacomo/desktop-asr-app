import type { SegmentView } from "@desktop-asr/contract";

type SpeakerSpan = SegmentView["speakerSpans"][number];
import { segmentSpeakerKey } from "./paragraphs.ts";

/**
 * Shift+Enter で発話を分けたときの話者（v3.0）。
 * - 複数話者の発話は、分けた左右それぞれで一番長く話している話者にそろえる。
 * - 左右が同じ話者になるとき（同じ話者でまとめた段落を区切った）は、後ろ側を別の話者にして改段落する。
 *   別の話者は、前の段落の話者 → 次の段落の話者 → 一覧の先頭からの順で、いまの話者と違うもの。
 */

/** [from, to)（書記素）で一番長く話している話者。区間が無ければ null（未割当）。 */
export function dominantSpeaker(
  spans: readonly Pick<SpeakerSpan, "from" | "to" | "speakerId">[],
  from: number,
  to: number,
): string | null {
  const length = new Map<string | null, number>();
  for (const span of spans) {
    const overlap = Math.min(span.to, to) - Math.max(span.from, from);
    if (overlap > 0) {
      length.set(span.speakerId, (length.get(span.speakerId) ?? 0) + overlap);
    }
  }
  let best: string | null = null;
  let bestLength = 0;
  for (const [id, n] of length) {
    if (n > bestLength) {
      best = id;
      bestLength = n;
    }
  }
  return best;
}

type Seg = Pick<SegmentView, "id" | "speakerSpans"> &
  Partial<Pick<SegmentView, "heading" | "paragraph">>;

/** いまの話者と違う話者の見当（無ければ undefined）。 */
export function otherSpeakerGuess(
  segments: readonly Seg[],
  index: number,
  current: string | null,
  speakerIds: readonly string[],
): string | null | undefined {
  const keyAt = (i: number) => segmentSpeakerKey(segments[i]!);
  const usable = (key: string | null | "mixed"): key is string =>
    typeof key === "string" && key !== "mixed" && key !== current;
  // 同じ段落（同じ話者が続く範囲）の外側を見る。
  let before = index - 1;
  while (before >= 0 && keyAt(before) === keyAt(index)) before -= 1;
  if (before >= 0 && usable(keyAt(before))) return keyAt(before) as string;
  let after = index + 1;
  while (after < segments.length && keyAt(after) === keyAt(index)) after += 1;
  if (after < segments.length && usable(keyAt(after))) return keyAt(after) as string;
  const any = speakerIds.find((id) => id !== current);
  if (any !== undefined) return any;
  return current === null ? undefined : null;
}

export interface SplitSpeakerPlan {
  left: string | null;
  right: string | null;
  /** 後ろ側の話者を見当で決めた（名前欄を開いて直せるようにする）。 */
  guessed: boolean;
}

/** offset（書記素）で分けたときの左右の話者。分けても段落が変わらないなら null を返す。 */
export function planSplitSpeakers(
  segments: readonly Seg[],
  index: number,
  offset: number,
  length: number,
  speakerIds: readonly string[],
): SplitSpeakerPlan | null {
  const segment = segments[index];
  if (!segment) return null;
  const spans = segment.speakerSpans;
  const left = dominantSpeaker(spans, 0, offset);
  const right = dominantSpeaker(spans, offset, length);
  if (left !== right) return { left, right, guessed: false };
  const other = otherSpeakerGuess(segments, index, left, speakerIds);
  if (other === undefined) return null;
  return { left, right: other, guessed: true };
}

/** index の発話より後ろで、同じ段落（同じ話者が続き、見出し・改段落の印の無い範囲）に入る発話の id。 */
export function paragraphTail(segments: readonly Seg[], index: number): string[] {
  const key = segments[index] ? segmentSpeakerKey(segments[index]) : undefined;
  const out: string[] = [];
  for (let i = index + 1; i < segments.length; i += 1) {
    const next = segments[i]!;
    if (key === "mixed" || segmentSpeakerKey(next) !== key) break;
    if (next.heading || next.paragraph) break;
    out.push(segments[i]!.id);
  }
  return out;
}

export interface ParagraphBreakPlan {
  /** 新しい段落に移す発話（境目の後ろから段落の終わりまで）。 */
  targets: string[];
  speaker: string | null;
}

/**
 * 発話の先頭・末尾の Shift+Enter（v3.0）: index の発話の前で段落を区切る。
 * 境目から段落の終わりまでを別の話者（見当）にする。もう段落の境目なら null。
 */
export function planParagraphBreak(
  segments: readonly Seg[],
  index: number,
  speakerIds: readonly string[],
): ParagraphBreakPlan | null {
  const segment = segments[index];
  const before = segments[index - 1];
  if (!segment || !before) return null;
  const key = segmentSpeakerKey(segment);
  if (key === "mixed" || segmentSpeakerKey(before) !== key) return null;
  const speaker = otherSpeakerGuess(segments, index, key, speakerIds);
  if (speaker === undefined) return null;
  return { targets: [segment.id, ...paragraphTail(segments, index)], speaker };
}
