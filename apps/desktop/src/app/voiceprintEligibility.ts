import type { SegmentView } from "@desktop-asr/contract";

type EnrollSegment = Pick<
  SegmentView,
  "start" | "end" | "timePrecision" | "speakerSpans" | "locked"
>;

/** 声紋登録に使う音声の条件（コアの品質検査と同じ。確認画面に出す）。 */
export const VOICEPRINT_CONDITIONS =
  "無音を除いて 3 秒以上（120 秒まで）の声・雑音が少ない（声と雑音の差 10 dB 以上）・音が割れていない・ひとりの声だけ";

/**
 * 選んだ発話から声紋を登録できない理由（登録できるなら `null`）。
 * 雑音・音割れ・無音を除いた長さは、音声を読むコアが登録のときに確かめて理由を知らせる。
 */
export function voiceprintEnrollBlocker(
  segment: EnrollSegment,
  sampleRate: number,
  hasAudio: boolean,
  readOnly: boolean,
): string | null {
  if (!hasAudio) return "この文書には音声がありません";
  if (readOnly) return "読み取り専用では登録できません";
  if (segment.locked) return "再認識中の発話は登録できません";
  if (!Number.isFinite(sampleRate) || sampleRate <= 0) {
    return "音声のサンプルレートがわかりません";
  }
  if (segment.timePrecision !== "segment" || segment.end <= segment.start) {
    return "時刻が確かな発話を選んでください";
  }
  const seconds = (segment.end - segment.start) / sampleRate;
  if (seconds < 3) {
    return `短すぎます（${seconds.toFixed(1)} 秒。3 秒以上の発話が必要）`;
  }
  if (new Set(segment.speakerSpans.map((span) => span.speakerId)).size > 1) {
    return "複数の話者が含まれています（ひとりの声だけの発話を選んでください）";
  }
  return null;
}

/** Voiceprint enrollment requires an explicitly selected, precise single-speaker utterance. */
export function canEnrollVoiceprintFromSegment(
  segment: EnrollSegment,
  sampleRate: number,
  hasAudio: boolean,
  readOnly: boolean,
): boolean {
  return (
    voiceprintEnrollBlocker(segment, sampleRate, hasAudio, readOnly) === null
  );
}
