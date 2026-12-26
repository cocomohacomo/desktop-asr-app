import type { SegmentView, SpeakerView } from "@desktop-asr/contract";

/**
 * 段落頭の名前欄での話者変更（v3.0 §3.2）。入力した名前から、送る操作を決める。
 *
 * | 入力した名前   | この段落だけ                     | すべて                                   |
 * |----------------|----------------------------------|------------------------------------------|
 * | 既存の別の話者 | AssignSpeaker（段落内）          | MergeSpeakers（元 → 入力した話者）       |
 * | 一覧にない名前 | CreateSpeaker → AssignSpeaker    | RenameSpeaker（元の話者の名前を変える）  |
 * | 空欄           | AssignSpeaker（未割当）          | 一括は出さない                           |
 *
 * 元が未割当・複数話者の段落は「この段落だけ」。元の話者がほかの発話に無ければ確認せず、
 * 一覧にない名前は改名、既存の話者は段落への割り当てにする。
 */
export type SpeakerChange =
  | { type: "assign"; speakerId: string | null }
  | { type: "createAssign"; name: string }
  | { type: "merge"; sourceId: string; targetId: string }
  | { type: "rename"; speakerId: string; name: string };

export type SpeakerRenamePlan =
  | { kind: "none" }
  | { kind: "apply"; change: SpeakerChange }
  | {
      kind: "ask";
      /** 元の話者の名前と、入力した名前。 */
      from: string;
      to: string;
      /** 段落の外で元の話者が付いている発話の数。 */
      others: number;
      paragraph: SpeakerChange;
      all: SpeakerChange;
    };

/** 発話に話者が（一部でも）付いている。 */
function hasSpeaker(segment: Pick<SegmentView, "speakerSpans">, id: string) {
  return segment.speakerSpans.some((span) => span.speakerId === id);
}

export function planSpeakerRename(input: {
  speakers: readonly Pick<SpeakerView, "id" | "name">[];
  segments: readonly Pick<SegmentView, "id" | "speakerSpans">[];
  paragraphIds: readonly string[];
  /** 段落の話者（未割当は null、複数話者は "mixed"）。 */
  original: string | null | "mixed";
  name: string;
}): SpeakerRenamePlan {
  const name = input.name.trim();
  const existing =
    name === ""
      ? null
      : (input.speakers.find(
          (s) => s.name.trim().toLowerCase() === name.toLowerCase(),
        ) ?? null);
  const paragraph: SpeakerChange =
    name === ""
      ? { type: "assign", speakerId: null }
      : existing
        ? { type: "assign", speakerId: existing.id }
        : { type: "createAssign", name };
  const original = input.original;
  if (original === null || original === "mixed") {
    if (original === null && name === "") return { kind: "none" };
    return { kind: "apply", change: paragraph };
  }
  if (existing?.id === original) {
    const current = input.speakers.find((s) => s.id === original);
    // 大文字・小文字だけ違う → 改名として扱う。
    return current && current.name !== name && name !== ""
      ? { kind: "apply", change: { type: "rename", speakerId: original, name } }
      : { kind: "none" };
  }
  if (name === "") return { kind: "apply", change: paragraph };
  const inParagraph = new Set(input.paragraphIds);
  const others = input.segments.filter(
    (s) => !inParagraph.has(s.id) && hasSpeaker(s, original),
  ).length;
  const all: SpeakerChange = existing
    ? { type: "merge", sourceId: original, targetId: existing.id }
    : { type: "rename", speakerId: original, name };
  if (others === 0) {
    return { kind: "apply", change: existing ? paragraph : all };
  }
  return {
    kind: "ask",
    from: input.speakers.find((s) => s.id === original)?.name ?? "",
    to: existing?.name ?? name,
    others,
    paragraph,
    all,
  };
}

/** 名前欄の候補（前方一致を先に、次に部分一致）。 */
export function speakerCandidates(
  speakers: readonly Pick<SpeakerView, "id" | "name">[],
  query: string,
  limit = 8,
): Pick<SpeakerView, "id" | "name">[] {
  const q = query.trim().toLowerCase();
  if (q === "") return speakers.slice(0, limit);
  const prefix = speakers.filter((s) => s.name.toLowerCase().startsWith(q));
  const inner = speakers.filter(
    (s) => !s.name.toLowerCase().startsWith(q) && s.name.toLowerCase().includes(q),
  );
  return [...prefix, ...inner].slice(0, limit);
}

/** 名前を打たずに作る話者の名前（使っていない「話者 n」）。 */
export function newSpeakerName(speakers: readonly Pick<SpeakerView, "name">[]): string {
  const used = new Set(speakers.map((s) => s.name.replace(/\s/g, "")));
  let n = 1;
  while (used.has(`話者${n}`)) n += 1;
  return `話者 ${n}`;
}
