import type { Command, CommandResult, DocumentView, TrimmedText } from "@desktop-asr/contract";
import { graphemeLength, graphemeSlice } from "../../app/textOffsets.ts";

type Span = { start: number; end: number };

/** 残す文字の範囲（書記素）。文字の時刻は発話の中に等分とみなす。 */
function keptText({ text, start, end }: { text: string } & Span, keep: Span): Span {
  const length = graphemeLength(text);
  const at = (sample: number) =>
    Math.round((Math.min(1, Math.max(0, (sample - start) / (end - start))) || 0) * length);
  return { start: at(keep.start), end: at(keep.end) };
}

/** `TrimAudio`。変えた文書を返す（変わらなければ同じもの）。 */
export function trimDocument(
  document: DocumentView,
  { keep }: Extract<Command, { type: "TrimAudio" }>,
): DocumentView | Extract<CommandResult, { status: "rejected" }> {
  const { audio } = document;
  if (!audio) {
    return { status: "rejected", code: "FeatureUnavailable", message: "切り取る音声がありません。" };
  }
  const { trim: _, ...rest } = document;
  if (!keep || (keep.start <= 0 && keep.end >= audio.totalSamples)) return rest;
  if (keep.end - keep.start < audio.sampleRate / 2) {
    return {
      status: "rejected",
      code: "NoValidTime",
      message: "残す音声が短すぎます。0.5 秒以上残してください。",
    };
  }
  const discarded = document.segments.flatMap((segment): TrimmedText[] => {
    const kept = keptText(segment, keep);
    const length = graphemeLength(segment.text);
    return [
      { segmentId: segment.id, start: 0, end: kept.start },
      { segmentId: segment.id, start: kept.end, end: length },
    ].filter((part) => part.end > part.start);
  });
  return { ...rest, trim: { keep, discarded } };
}

/** 保存で切り取った後の文書。切り取っていなければ null。 */
export function trimmedDocument(document: DocumentView): DocumentView | null {
  const { trim, audio, ...rest } = document;
  if (!trim || !audio) return null;
  const { keep } = trim;
  const moved = (span: Span) => ({
    start: Math.max(span.start, keep.start) - keep.start,
    end: Math.min(span.end, keep.end) - keep.start,
  });
  const inside = (span: Span) => span.end > keep.start && span.start < keep.end;
  return {
    ...rest,
    audio: { ...audio, totalSamples: keep.end - keep.start },
    chunks: rest.chunks.filter(inside).map((c) => ({ ...c, ...moved(c) })),
    segments: rest.segments.filter(inside).flatMap((segment) => {
      const kept = keptText(segment, keep);
      const text = graphemeSlice(segment.text, kept.start, kept.end);
      return text ? [{ ...segment, ...moved(segment), text }] : [];
    }),
    docRevision: document.docRevision + 1,
  };
}
