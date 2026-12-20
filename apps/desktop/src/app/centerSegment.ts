// 発話を本文の表示範囲の中央へ送る（アクティブになったとき・タイムラインから移ったとき）。

/** 表示範囲の高さに対して、これより高い発話は中央ではなく先頭を合わせる（頭が切れないように）。 */
const TALL_RATIO = 0.9;

/**
 * 発話の要素を表示範囲の中央へスクロールする。先頭・末尾の近くで中央にできないときは、
 * ブラウザがいちばん近い位置（端）で止める。動きを減らす設定なら一瞬で移す。
 */
export function centerSegmentElement(el: HTMLElement, scroller: HTMLElement | null): void {
  const reduce =
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const height = scroller?.clientHeight ?? window.innerHeight;
  const tall = el.getBoundingClientRect().height > height * TALL_RATIO;
  el.scrollIntoView?.({ block: tall ? "start" : "center", behavior: reduce ? "auto" : "smooth" });
}

/** 発話の ID から要素を探して中央へ送る。見つからなければ false。 */
export function centerSegment(segmentId: string, scroller: HTMLElement | null): boolean {
  const el = window.document.getElementById(`segment-${segmentId}`);
  if (!el) return false;
  centerSegmentElement(el, scroller);
  return true;
}
