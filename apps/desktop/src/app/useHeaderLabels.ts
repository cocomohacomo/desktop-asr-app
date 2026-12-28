import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { useUiPrefs } from "./uiPrefs.ts";

/**
 * 広い順の出し方。プロジェクトの題名を出すか（`compact` は間隔も詰め、長いファイル名を省略する）と、
 * あまり使わない操作を「その他」へ移す段階（`data-more` がこの値以下のボタンを隠す）。
 */
const STEPS = [
  { title: "on", more: 0 },
  { title: "off", more: 0 },
  { title: "off", more: 1 },
  { title: "off", more: 2 },
  { title: "compact", more: 2 },
  { title: "compact", more: 3 },
] as const;

/** スマホの幅（2 段のヘッダー）。 */
const NARROW = 600;

/**
 * 編集画面のヘッダーを幅に収める。操作の名前はボタンの大きさが「中」以上なら必ず出し、足りない分は
 * 「その他」へ移す。ファイル名の長さや録音中のボタンで要る幅が変わるので、決まった幅で切り替えず、
 * 実際に収まるかを測る。返す `more` は今の段階。
 */
export function useHeaderLabels(): { ref: RefObject<HTMLElement | null>; more: number } {
  const ref = useRef<HTMLElement>(null);
  const [more, setMore] = useState(0);
  const { buttonSize } = useUiPrefs();
  useLayoutEffect(() => {
    const header = ref.current;
    const scroller = header?.querySelector<HTMLElement>("[data-header-scroller]");
    if (!header || !scroller) return;
    header.dataset.commandLabels = buttonSize === "small" ? "none" : "all";
    const parts = [...scroller.children, ...header.children].filter((el) => el !== scroller);
    const sizes = () => [header, ...parts].map((el) => el.getBoundingClientRect().width).join();
    let measured = "";
    const fit = () => {
      // 自分で変えた大きさの知らせでは測り直さない。
      if (sizes() === measured) return;
      const steps = header.clientWidth <= NARROW ? STEPS.slice(-1) : STEPS;
      for (const step of steps) {
        header.dataset.title = step.title;
        header.dataset.moreLevel = String(step.more);
        if (scroller.scrollWidth <= scroller.clientWidth) break;
      }
      measured = sizes();
      setMore(Number(header.dataset.moreLevel));
    };
    fit();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(fit);
    for (const el of [header, ...parts]) observer.observe(el);
    return () => observer.disconnect();
  }, [buttonSize]);
  return { ref, more };
}
