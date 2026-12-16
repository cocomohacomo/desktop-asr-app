/**
 * 本文の行間（文字の大きさに対する倍率）。この PC の表示の好み。
 * 段落と段落のあいだも行間に合わせて広がる（`Transcript.module.css` の `--line-height`）。
 */

export const DEFAULT_LINE_HEIGHT = 1.5;
export const MIN_LINE_HEIGHT = 1.2;
export const MAX_LINE_HEIGHT = 2.4;
export const LINE_HEIGHT_STEP = 0.1;

const KEY = "desktop-asr.lineHeight";

/** 範囲外・数値でない値は、近い端か既定に収める（0.1 刻み）。 */
export function clampLineHeight(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_LINE_HEIGHT;
  const clamped = Math.min(MAX_LINE_HEIGHT, Math.max(MIN_LINE_HEIGHT, value));
  return Math.round(clamped * 10) / 10;
}

/** 保存した行間（無ければ既定）。 */
export function loadLineHeight(
  storage: Pick<Storage, "getItem"> | null = safeStorage(),
): number {
  const raw = storage?.getItem(KEY);
  if (raw == null || raw.trim() === "") return DEFAULT_LINE_HEIGHT;
  return clampLineHeight(Number(raw));
}

export function saveLineHeight(
  value: number,
  storage: Pick<Storage, "setItem"> | null = safeStorage(),
) {
  storage?.setItem(KEY, String(clampLineHeight(value)));
}

function safeStorage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}
