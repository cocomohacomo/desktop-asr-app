import { useEffect, useRef, useState } from "react";
import { typewriterStep } from "./typewriter.ts";

/** `text` を `rate` 文字/秒で表示する（UX-15）。`text` が空になれば表示もすぐ消す。 */
export function useTypewriter(text: string, rate: number): string {
  const [shown, setShown] = useState(rate > 0 ? "" : text);
  const shownRef = useRef(shown);
  useEffect(() => {
    if (rate <= 0 || !text) {
      shownRef.current = text;
      setShown(text);
      return;
    }
    let frame = 0;
    let last = performance.now();
    let carry = 0;
    const tick = (now: number) => {
      carry += now - last;
      last = now;
      const next = typewriterStep(shownRef.current, text, carry, rate);
      if (next !== shownRef.current) {
        // 1 文字分の時間を使った分だけ持ち越しを減らす（端数は次へ）。
        carry = carry % (1000 / rate);
        shownRef.current = next;
        setShown(next);
      }
      if (next !== text) frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [text, rate]);
  return shown;
}
