import { useEffect, type RefObject } from "react";

/** 本文の終わりからこの距離までなら、終わりを見ているとみなす（px）。 */
const NEAR_END = 120;

/**
 * 本文の終わりの行（途中の文字・聞き取り中）が伸びたら、見えるところまで滑らかに送る。
 * 終わりを見ているときだけで、本文を直している間・前の方を読んでいる間は動かさない。
 */
export function useFollowTail(
  bodyRef: RefObject<HTMLElement | null>,
  tailRef: RefObject<HTMLElement | null>,
  shown: boolean,
) {
  useEffect(() => {
    const tail = tailRef.current;
    if (!shown || !tail || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      const body = bodyRef.current;
      if (!body || body.contains(window.document.activeElement)) return;
      if (body.scrollHeight - body.scrollTop - body.clientHeight > NEAR_END) return;
      tail.scrollIntoView({ block: "nearest", behavior: "smooth" });
    });
    observer.observe(tail);
    return () => observer.disconnect();
  }, [bodyRef, tailRef, shown]);
}
