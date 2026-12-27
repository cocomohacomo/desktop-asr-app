import { useLayoutEffect, useRef, type RefObject } from "react";

/** 広い順の出し方。操作の名前（全部・主なものだけ・なし）と、プロジェクトの題名を出すか（`compact` は間隔も詰め、長いファイル名を省略する）。 */
const STEPS = [
  { labels: "all", title: "on" },
  { labels: "all", title: "off" },
  { labels: "main", title: "on" },
  { labels: "main", title: "off" },
  { labels: "main", title: "compact" },
  { labels: "none", title: "on" },
  { labels: "none", title: "off" },
  { labels: "none", title: "compact" },
] as const;

/** スマホの幅（2 段のヘッダー）では、アイコンだけにする。 */
const NARROW = 600;

/**
 * 編集画面のヘッダーで、幅に収まる範囲で操作の名前を出す。
 * ファイル名の長さや録音中のボタンで要る幅が変わるので、決まった幅で切り替えず、実際に収まるかを測る。
 */
export function useHeaderLabels(): RefObject<HTMLElement | null> {
  const ref = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    const header = ref.current;
    const scroller = header?.querySelector<HTMLElement>("[data-header-scroller]");
    if (!header || !scroller) return;
    const apply = (step: (typeof STEPS)[number]) => {
      header.dataset.commandLabels = step.labels;
      header.dataset.title = step.title;
    };
    const parts = [...scroller.children, ...header.children].filter((el) => el !== scroller);
    const sizes = () => [header, ...parts].map((el) => el.getBoundingClientRect().width).join();
    let measured = "";
    const fit = () => {
      // 自分で変えた大きさの知らせでは測り直さない。
      if (sizes() === measured) return;
      const narrow = header.clientWidth <= NARROW;
      for (const step of narrow ? STEPS.slice(-3, -1) : STEPS) {
        apply(step);
        if (scroller.scrollWidth <= scroller.clientWidth) break;
      }
      measured = sizes();
    };
    fit();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(fit);
    for (const el of [header, ...parts]) observer.observe(el);
    return () => observer.disconnect();
  }, []);
  return ref;
}
