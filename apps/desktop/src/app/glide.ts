/** 目で追えるように、これだけの時間をかけて動かす（ミリ秒）。 */
const GLIDE_MS = 220;

/** `from` から `to` までを `put` で滑らかに動かす。動きを減らす設定なら一度で移す。返り値で途中で止める。 */
export function glide(from: number, to: number, put: (top: number) => void, onEnd?: () => void): () => void {
  let frame = 0;
  if (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) {
    put(to);
    onEnd?.();
    return () => {};
  }
  const begin = performance.now();
  const tick = () => {
    const t = Math.min(1, (performance.now() - begin) / GLIDE_MS);
    put(from + (to - from) * (1 - (1 - t) ** 3));
    if (t < 1) frame = requestAnimationFrame(tick);
    else onEnd?.();
  };
  tick();
  return () => cancelAnimationFrame(frame);
}
