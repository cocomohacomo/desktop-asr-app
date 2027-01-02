// 音声の前後の切り取り（ADR-0003 §7.3）。保存するまでは残す範囲を持つだけで、音声も本文も変わらない。
import type { DocumentView, SampleSpan } from "@desktop-asr/contract";
import { formatDuration } from "./format.ts";
import { tr } from "../i18n.ts";

/** 残す範囲の端。`start` より前と `end` より後ろを切り取る。 */
export type TrimEdge = "start" | "end";

/** 残す音声の最短（秒）。コアの下限と同じ。 */
const SHORTEST_SECONDS = 0.5;

type TrimDocument = Pick<DocumentView, "audio" | "trim">;

/** 残す範囲（切り取っていなければ全体）。音声が無ければ null。 */
export function keptSpan({ audio, trim }: TrimDocument): SampleSpan | null {
  return audio ? (trim?.keep ?? { start: 0, end: audio.totalSamples }) : null;
}

/** 端を `at` へ動かした残す範囲。もう一方の端を越えず、最短の長さを残す。 */
export function movedSpan(document: TrimDocument, edge: TrimEdge, at: number): SampleSpan | null {
  const { audio } = document;
  const kept = keptSpan(document);
  if (!audio || !kept) return null;
  const shortest = Math.ceil(audio.sampleRate * SHORTEST_SECONDS);
  return edge === "start"
    ? { start: Math.max(0, Math.min(Math.round(at), kept.end - shortest)), end: kept.end }
    : {
        start: kept.start,
        end: Math.min(audio.totalSamples, Math.max(Math.round(at), kept.start + shortest)),
      };
}

/** `TrimAudio` に渡す範囲。全体を残すなら null（切り取りをやめる）。 */
export function trimTarget({ audio }: TrimDocument, span: SampleSpan): SampleSpan | null {
  return audio && (span.start > 0 || span.end < audio.totalSamples) ? span : null;
}

/** 切り取る長さ（「先頭 00:32.400と末尾 01:05.000」）。切り取っていなければ null。 */
export function trimSummary({ audio, trim }: TrimDocument): string | null {
  if (!audio || !trim) return null;
  const parts = [
    [tr("trim.trimSummaryParts"), trim.keep.start],
    [tr("trim.trimSummaryParts2"), audio.totalSamples - trim.keep.end],
  ] as const;
  return parts
    .filter(([, length]) => length > 0)
    .map(([where, length]) => `${where} ${formatDuration(length, audio.sampleRate)}`)
    .join(tr("trim.trimSummaryJoin"));
}
