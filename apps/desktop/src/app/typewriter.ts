/**
 * 文字送り（UX-15, 基本仕様 16.34.2）。認識の確定とは独立した表示だけの演出で、溜まったら速めて追いつく
 * （内容は落とさない）。途中の文字はここで、確定した本文は `textReveal.ts` で送る。
 */

/** 既定の速さ（文字/秒）。 */
export const DEFAULT_PARTIAL_RATE = 20;
/** 選べる速さ。0 は文字送りなし（すぐ全部出す）。 */
export const PARTIAL_RATES = [0, 10, 20, 40] as const;
/** 溜まった文字は、この秒数で出し切る速さまで速める（一度にまとめては出さない）。 */
const CATCH_UP_SEC = 1.5;

/**
 * 表示待ちが `backlog` 文字のときの速さ（文字/秒）。溜まっているほど速く、減るにつれて `rate` へ戻る。
 */
export function flowSpeed(backlog: number, rate: number): number {
  return Math.max(rate, backlog / CATCH_UP_SEC);
}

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
 * 今の表示 `shown` から、`elapsedMs` 経った後の表示と、使い切れなかった時間（次へ持ち越す）を返す。
 * 認識の書き換えで途中が変わっても、出した長さは戻さずにその場で置き換える（消えて打ち直しに見えない）。
 */
export function typewriterStep(
  shown: string,
  target: string,
  elapsedMs: number,
  rate: number,
): { text: string; restMs: number } {
  if (rate <= 0) return { text: target, restMs: 0 };
  const want = graphemes(target);
  const have = Math.min(want.length, graphemes(shown).length);
  const perChar = 1000 / flowSpeed(want.length - have, rate);
  const add = Math.max(0, Math.floor(elapsedMs / perChar));
  return {
    text: want.slice(0, have + add).join(""),
    restMs: have + add >= want.length ? 0 : elapsedMs - add * perChar,
  };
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
