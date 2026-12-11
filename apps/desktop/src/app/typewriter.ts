/**
 * Partial の文字送り（UX-15）。認識の確定（Final）とは独立した表示だけの演出で、
 * 表示が遅れすぎたら演出を縮めて追いつく（内容は落とさない）。
 */

/** 既定の速さ（文字/秒）。 */
export const DEFAULT_PARTIAL_RATE = 20;
/** 選べる速さ。0 は文字送りなし（すぐ全部出す）。 */
export const PARTIAL_RATES = [0, 10, 20, 40] as const;
/** これ以上遅れたら、遅れがこの秒数分に収まるまで一気に出す。 */
const MAX_LAG_SEC = 1.5;

const segmenter =
  typeof Intl !== "undefined" && "Segmenter" in Intl
    ? new Intl.Segmenter("ja", { granularity: "grapheme" })
    : null;

function graphemes(text: string): string[] {
  return segmenter
    ? [...segmenter.segment(text)].map((s) => s.segment)
    : [...text];
}

/**
 * 今の表示 `shown` から、`elapsedMs` 経った後の表示を返す。
 * 目標 `target` と共通の先頭は残し（認識の書き換えで違う部分は消す）、`rate` 文字/秒で書き足す。
 */
export function typewriterStep(
  shown: string,
  target: string,
  elapsedMs: number,
  rate: number,
): string {
  if (rate <= 0) return target;
  const want = graphemes(target);
  const have = graphemes(shown);
  let common = 0;
  while (
    common < have.length &&
    common < want.length &&
    have[common] === want[common]
  ) {
    common += 1;
  }
  const backlog = want.length - common;
  const maxLag = Math.ceil(rate * MAX_LAG_SEC);
  const step = Math.max(0, Math.floor((elapsedMs / 1000) * rate));
  const add = backlog > maxLag ? backlog - maxLag + step : step;
  return want.slice(0, Math.min(want.length, common + add)).join("");
}

const KEY = "desktop-asr.partialRate";

/** 保存した速さ（この PC の表示の好み。無ければ既定）。 */
export function loadPartialRate(
  storage: Pick<Storage, "getItem"> | null = safeStorage(),
): number {
  const value = Number(storage?.getItem(KEY));
  return (PARTIAL_RATES as readonly number[]).includes(value) &&
    storage?.getItem(KEY) != null
    ? value
    : DEFAULT_PARTIAL_RATE;
}

export function savePartialRate(
  rate: number,
  storage: Pick<Storage, "setItem"> | null = safeStorage(),
) {
  storage?.setItem(KEY, String(rate));
}

function safeStorage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}
