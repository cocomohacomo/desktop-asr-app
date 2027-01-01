import type { DocumentView, SegmentView, VoiceprintProfileView } from "@desktop-asr/contract";
import { ENROLL_MAX_SECONDS } from "./limits.ts";
import { nameKey } from "./speakerRename.ts";
import { voiceprintEnrollBlocker } from "./voiceprintEligibility.ts";

/** 声紋を登録する前の確認に出すもの。 */
export interface VoiceprintRequest {
  segmentId: string;
  /** 登録名の初期値。 */
  displayName: string;
  /** 登録済みの声紋に声を足すとき。無ければ新しい声紋を作る。 */
  profileId?: string;
}

/**
 * 話者と同じ名前の声紋。文書の話者と声紋は別々に保存していて、つながりは名前だけ
 * （大文字・小文字と、数字の全角・半角は区別しない）。
 */
export function voiceprintOf(
  profiles: readonly VoiceprintProfileView[],
  speakerName: string,
): VoiceprintProfileView | undefined {
  const key = nameKey(speakerName);
  return profiles.find((p) => nameKey(p.displayName) === key);
}

/**
 * 話者の声紋に使う発話。カーソルのある発話がその人のもので、条件に合えばそれを使う。
 * 合わなければ、その人だけが話している発話のうち、ほかの人と重ならない、いちばん長いもの
 * （すべて重なるときは、いちばん長いもの）。使えるものが無ければ `null`。
 */
export function voiceprintSegment(
  document: Pick<DocumentView, "segments" | "audio">,
  speakerId: string,
  activeSegmentId: string | null,
): SegmentView | null {
  const rate = document.audio?.sampleRate ?? 0;
  const usable = document.segments.filter(
    (s) =>
      s.speakerSpans.length > 0 &&
      s.speakerSpans.every((span) => span.speakerId === speakerId) &&
      s.end - s.start <= ENROLL_MAX_SECONDS * rate &&
      voiceprintEnrollBlocker(s, rate, Boolean(document.audio), false) === null,
  );
  const active = usable.find((s) => s.id === activeSegmentId);
  if (active) return active;
  usable.sort((a, b) => b.end - b.start - (a.end - a.start));
  const alone = usable.find(
    (s) => !document.segments.some((o) => o.id !== s.id && o.start < s.end && o.end > s.start),
  );
  return alone ?? usable[0] ?? null;
}
