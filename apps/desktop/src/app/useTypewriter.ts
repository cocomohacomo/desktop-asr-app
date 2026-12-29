import { useEffect, useRef, useState } from "react";
import { typewriterStep } from "./typewriter.ts";

/** `text` を `rate` 文字/秒で表示する（UX-15）。`text` が空になれば表示もすぐ消す。 */
export function useTypewriter(text: string, rate: number): string {
  const carry = useRef(0);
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
    const tick = (now: number) => {
      const step = typewriterStep(shownRef.current, text, carry.current + (now - last), rate);
      carry.current = step.restMs;
      last = now;
      const next = step.text;
      if (next !== shownRef.current) {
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
