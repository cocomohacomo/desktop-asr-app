import type { DocumentView, SegmentView } from "@desktop-asr/contract";
import { primarySpeakerLabel } from "./speakerText.ts";

/**
 * 本文の段落（v3.0 編集画面）。話者が変わる位置で段落を分け、
 * 同じ話者が続くセグメントはチャンクをまたいでも 1 段落につなげる。
 */
export interface Paragraph {
  /** 段落の識別子（先頭セグメントの ID）。 */
  id: string;
  /** 話者の識別。単独の話者 ID、未割当は null、複数話者のセグメントは "mixed"。 */
  speakerId: string | null | "mixed";
  /** 段落頭に出す名前（`名前 : ` の名前部分）。 */
  label: string;
  segments: SegmentView[];
  /** segments と同じ並び。前のセグメントとの間に空白を入れるか（欧文どうし）。 */
  spaceBefore: boolean[];
  /** 段落の前に置く見出し（先頭の発話の見出し）。 */
  heading?: string;
}

type SpeakerKey = string | null | "mixed";

/** セグメントの話者。話者が 1 人ならその ID（未割当は null）、複数なら "mixed"。 */
export function segmentSpeakerKey(
  segment: Pick<SegmentView, "speakerSpans">,
): SpeakerKey {
  const ids = new Set(segment.speakerSpans.map((span) => span.speakerId));
  if (ids.size > 1) return "mixed";
  return segment.speakerSpans[0]?.speakerId ?? null;
}

const LATIN_END = /[A-Za-z0-9.,!?;:)'"\]]$/;
const LATIN_START = /^[A-Za-z0-9('"[]/;

/** 欧文どうしが続くときだけ間に空白を入れる（和文は詰める）。 */
export function needsSpaceBetween(previous: string, next: string): boolean {
  return LATIN_END.test(previous.trimEnd()) && LATIN_START.test(next.trimStart());
}

export function buildParagraphs(
  segments: readonly SegmentView[],
  names: ReadonlyMap<string, string>,
): Paragraph[] {
  const paragraphs: Paragraph[] = [];
  for (const segment of segments) {
    const key = segmentSpeakerKey(segment);
    const last = paragraphs.at(-1);
    // 複数話者のセグメントは文中に話者名が入るので、前後とつなげない。見出し・改段落の印のある発話から新しい段落。
    if (last && key !== "mixed" && last.speakerId === key && !segment.heading && !segment.paragraph) {
      const previous = last.segments.at(-1)!;
      last.segments.push(segment);
      last.spaceBefore.push(needsSpaceBetween(previous.text, segment.text));
      continue;
    }
    paragraphs.push({
      id: segment.id,
      speakerId: key,
      label: primarySpeakerLabel(segment, names),
      segments: [segment],
      spaceBefore: [false],
      ...(segment.heading ? { heading: segment.heading } : {}),
    });
  }
  return paragraphs;
}

/** 長い段落を行のまとまりに分け始める発話の数。これより短い段落は 1 つのまま。 */
const LONG_PARAGRAPH = 40;
/** 長い段落の行のまとまり 1 つの、発話の数の目安。 */
const LINE_BLOCK = 24;

/** 文字列から決まる数（FNV-1a）。 */
function hashOf(text: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < text.length; i += 1) {
    hash = Math.imul(hash ^ text.charCodeAt(i), 0x01000193) >>> 0;
  }
  return hash;
}

/**
 * 段落の発話を行のまとまり（表示だけの改行）に分け、各まとまりの始まりの位置を返す。
 *
 * 話者の付いていない長い録音は全体が 1 つの段落になる。1 つの塊のままだと、発話が 1 つ増えるたびに
 * ブラウザが段落のすべての行を組み直し、長くなるほど重くなって画面が止まる。
 * 分ける位置は発話の ID だけで決める。前から数えて決めると、途中で発話が増減したときに後ろの
 * まとまりがすべてずれて作り直され、キャレットのある発話からフォーカスが外れるため。
 */
export function lineBlockStarts(segments: readonly { id: string }[]): number[] {
  const starts = [0];
  for (let i = LONG_PARAGRAPH; i < segments.length; i += 1) {
    if (hashOf(segments[i]!.id) % LINE_BLOCK === 0) starts.push(i);
  }
  return starts;
}

/** 段落のまとまり 1 つの、段落の数の目安。 */
const PARAGRAPH_BLOCK = 16;

/**
 * 段落を十数個ずつのまとまりに分ける（見た目は変わらない）。
 *
 * 段落が 1 つずつ並んでいると、見えていない段落の中を省いても、並びをたどる手間が画面の描き直しの
 * たびに段落の数だけかかる。分ける位置は、行のまとまりと同じ理由で段落の ID だけで決める。
 * 前と中身の同じまとまりは前のものを返し、描き直さずに済ませる。
 */
export function paragraphBlocks(
  previous: readonly (readonly Paragraph[])[],
  paragraphs: readonly Paragraph[],
): (readonly Paragraph[])[] {
  const blocks: Paragraph[][] = [];
  paragraphs.forEach((paragraph, i) => {
    if (i === 0 || hashOf(paragraph.id) % PARAGRAPH_BLOCK === 0) blocks.push([]);
    blocks.at(-1)!.push(paragraph);
  });
  const before = new Map(previous.map((block) => [block[0]!.id, block]));
  return blocks.map((block) => {
    const old = before.get(block[0]!.id);
    return old?.length === block.length && old.every((p, i) => p === block[i]) ? old : block;
  });
}

/**
 * 作り直した段落のうち、前と中身の同じものを前のものへ置き換える。
 * 文書が更新されても、変わっていない段落を描き直さずに済ませるため（発話の同一性は applyPatch が保つ）。
 */
export function reuseParagraphs(
  previous: readonly Paragraph[],
  next: Paragraph[],
): Paragraph[] {
  if (previous.length === 0) return next;
  const before = new Map(previous.map((paragraph) => [paragraph.id, paragraph]));
  return next.map((paragraph) => {
    const old = before.get(paragraph.id);
    // spaceBefore・heading・speakerId は発話から決まる。label は話者名の一覧にもよる。
    return old &&
      old.label === paragraph.label &&
      old.segments.length === paragraph.segments.length &&
      old.segments.every((segment, i) => segment === paragraph.segments[i])
      ? old
      : paragraph;
  });
}

/** 文書の段落の並びと、その発話の入っている段落。 */
export function paragraphOf(
  doc: DocumentView,
  segmentId: string,
  names: ReadonlyMap<string, string>,
) {
  const all = buildParagraphs(doc.segments, names);
  const index = all.findIndex((p) => p.segments.some((s) => s.id === segmentId));
  return { all, index, paragraph: all[index] };
}
