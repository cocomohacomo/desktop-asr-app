import type { SegmentView, SpeakerView } from "@desktop-asr/contract";

/** 発話に出てくる話者（話者範囲の順、重複なし）。話者の無い範囲は `null`。 */
export function segmentSpeakerIds(segment: SegmentView): (string | null)[] {
  if (segment.speakerSpans.length === 0) return [null];
  return [...new Set(segment.speakerSpans.map((s) => s.speakerId))];
}

export interface SpeakerGroup {
  /** 話者 ID（未割当は `null`）。 */
  id: string | null;
  name: string;
  role: string | null;
  /** その話者が話す発話（文書の順）。 */
  segmentIds: string[];
  /** 話した長さの目安（サンプル）。発話の長さを話者範囲の文字数で按分する。 */
  samples: number;
}

/**
 * 話者別の表示（話者の一覧の順、最後に未割当）。発話のない話者も出す（統合・削除の対象）。
 * 未割当は発話があるときだけ出す。
 */
export function speakerGroups(
  segments: readonly SegmentView[],
  speakers: readonly SpeakerView[],
): SpeakerGroup[] {
  const groups = new Map<string | null, SpeakerGroup>();
  for (const s of speakers) {
    groups.set(s.id, {
      id: s.id,
      name: s.name,
      role: s.role,
      segmentIds: [],
      samples: 0,
    });
  }
  const unassigned: SpeakerGroup = {
    id: null,
    name: "未割当",
    role: null,
    segmentIds: [],
    samples: 0,
  };
  for (const segment of segments) {
    const length = segment.end - segment.start;
    const chars = Math.max(1, segment.text.length);
    const share = new Map<string | null, number>();
    if (segment.speakerSpans.length === 0) share.set(null, chars);
    for (const span of segment.speakerSpans) {
      share.set(
        span.speakerId,
        (share.get(span.speakerId) ?? 0) + Math.max(0, span.to - span.from),
      );
    }
    const total = [...share.values()].reduce((a, b) => a + b, 0) || 1;
    for (const [id, n] of share) {
      const group = (id != null ? groups.get(id) : undefined) ?? unassigned;
      if (group.segmentIds.at(-1) !== segment.id) {
        group.segmentIds.push(segment.id);
      }
      group.samples += Math.round((length * n) / total);
    }
  }
  const list = [...groups.values()];
  if (unassigned.segmentIds.length > 0) list.push(unassigned);
  return list;
}

export type ReviewKind = "suggestion" | "autoReplaced" | "unassigned" | "locked";

export const REVIEW_LABEL: Record<ReviewKind, string> = {
  suggestion: "修正の候補",
  autoReplaced: "自動で置き換えた語",
  unassigned: "話者が未割当",
  locked: "再認識でロック中",
};

/** 確認が要る発話（ライブラリの提案・自動置換・話者識別・再認識の結果から）。 */
export function reviewQueues(
  segments: readonly SegmentView[],
): Record<ReviewKind, string[]> {
  const queues: Record<ReviewKind, string[]> = {
    suggestion: [],
    autoReplaced: [],
    unassigned: [],
    locked: [],
  };
  for (const segment of segments) {
    if (segment.suggestions.length > 0) queues.suggestion.push(segment.id);
    if (segment.autoReplaced) queues.autoReplaced.push(segment.id);
    if (segmentSpeakerIds(segment).includes(null)) {
      queues.unassigned.push(segment.id);
    }
    if (segment.locked) queues.locked.push(segment.id);
  }
  return queues;
}

/**
 * 今の発話の次にある対象（文書の順。最後まで来たら先頭へ戻る）。
 * `order` は文書の発話 ID の順、`ids` は対象（文書の順）。
 */
export function nextInOrder(
  order: readonly string[],
  ids: readonly string[],
  current: string | null,
): string | null {
  if (ids.length === 0) return null;
  const at = current == null ? -1 : order.indexOf(current);
  if (at < 0) return ids[0]!;
  const position = new Map(order.map((id, i) => [id, i] as const));
  return ids.find((id) => (position.get(id) ?? -1) > at) ?? ids[0]!;
}
