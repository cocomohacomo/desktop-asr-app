/** 発話と発話のあいだ（px）。この PC の表示の好み。 */

export const DEFAULT_SEGMENT_GAP = 0;
export const MIN_SEGMENT_GAP = 0;
export const MAX_SEGMENT_GAP = 48;

const KEY = "desktop-asr.segmentGap";

/** 範囲外・数値でない値は、近い端か既定に収める。 */
export function clampSegmentGap(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_SEGMENT_GAP;
  return Math.min(
    MAX_SEGMENT_GAP,
    Math.max(MIN_SEGMENT_GAP, Math.round(value)),
  );
}

/** 保存した間隔（無ければ既定の 0px）。 */
export function loadSegmentGap(
  storage: Pick<Storage, "getItem"> | null = safeStorage(),
): number {
  const raw = storage?.getItem(KEY);
  if (raw == null || raw.trim() === "") return DEFAULT_SEGMENT_GAP;
  return clampSegmentGap(Number(raw));
}

export function saveSegmentGap(
  gap: number,
  storage: Pick<Storage, "setItem"> | null = safeStorage(),
) {
  storage?.setItem(KEY, String(clampSegmentGap(gap)));
}

function safeStorage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}
