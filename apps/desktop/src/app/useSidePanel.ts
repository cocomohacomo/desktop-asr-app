import { useEffect, useRef, useState, type RefObject } from "react";
import type { SidePanelTab } from "./editorCommands.ts";
import { getUiPrefs, updateUiPrefs, useUiPrefs } from "./uiPrefs.ts";

/** これより狭い窓では、ピン留めしていても本文に重ねて一時的に出す。 */
const NARROW = "(max-width: 900px)";
/** マウスを載せてから出すまで・外れてから隠すまで（ms）。通り過ぎただけで出入りさせない。 */
const SHOW_DELAY = 180;
const HIDE_DELAY = 350;

export interface SidePanel {
  open: boolean;
  /** 本文を押しのけずに重ねて出している（マウスかフォーカスが外れると隠れる）。 */
  overlay: boolean;
  /** 狭い窓（ピン留めできない）。 */
  narrow: boolean;
  pinned: boolean;
  width: number;
  tab: SidePanelTab;
  show: (next: SidePanelTab) => void;
  /** 本文の横に並べて出す（空の文書のカードを隠さない）。`release` か、閉じるまで残す。 */
  showBeside: (next: SidePanelTab) => void;
  release: () => void;
  /** マウスを載せたときに、最後に見ていたものを出す。 */
  peek: () => void;
  close: () => void;
  toggle: () => void;
  setPinned: (pinned: boolean) => void;
  setWidth: (width: number) => void;
}

/**
 * サイドメニューのパネルの開閉。ピン留めしていれば開いたままで、開閉を覚える。ピン留めしていなければ
 * 一時的に重ねて出すだけで、覚えない。
 */
export function useSidePanel(): SidePanel {
  const { open, pinned, width, tab } = useUiPrefs().sideMenu;
  const [narrow, setNarrow] = useState(() => window.matchMedia(NARROW).matches);
  const [peeking, setPeeking] = useState(false);
  const [beside, setBeside] = useState(false);
  useEffect(() => {
    const media = window.matchMedia(NARROW);
    const update = () => {
      setNarrow(media.matches);
      setPeeking(false);
    };
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);
  const overlay = narrow || !(pinned || beside);
  const shown = overlay ? peeking : beside || open;
  const setTab = (next: SidePanelTab) => {
    if (getUiPrefs().sideMenu.tab !== next) updateUiPrefs({ sideMenu: { tab: next } });
  };
  const setOpen = (value: boolean) => {
    if (beside && !narrow) {
      if (!value) setBeside(false);
      if (!value && pinned) updateUiPrefs({ sideMenu: { open: false } });
    } else if (overlay) setPeeking(value);
    else updateUiPrefs({ sideMenu: { open: value } });
  };
  return {
    open: shown,
    overlay,
    narrow,
    pinned: pinned && !narrow,
    width,
    tab,
    show: (next) => {
      setTab(next);
      setOpen(true);
    },
    showBeside: (next) => {
      setTab(next);
      if (narrow) setPeeking(true);
      else setBeside(true);
    },
    release: () => setBeside(false),
    peek: () => {
      if (overlay) setPeeking(true);
    },
    close: () => setOpen(false),
    toggle: () => setOpen(!shown),
    setPinned: (value) => {
      // 留めても外しても、見えているものはそのまま残す。
      setPeeking(!value);
      setBeside(false);
      updateUiPrefs({ sideMenu: { pinned: value, open: value } });
    },
    setWidth: (value) => updateUiPrefs({ sideMenu: { width: value } }),
  };
}

/** パネルから開いた一覧・確認の中（面の外に描かれるが、パネルの続きとして扱う）。 */
const PART_OF_PANEL = "[data-popover], [aria-modal]";

/** 文字の欄か、キーで選んだものにフォーカスがある（マウスで押しただけのボタンは数えない）。 */
function holdsFocus(root: HTMLElement): boolean {
  const focused = window.document.activeElement;
  return focused !== null && root.contains(focused) && focused.matches(":focus-visible");
}

/**
 * 重ねて出しているパネルを、マウスとフォーカスに合わせて出し入れする。見出しの列かパネルにマウスを
 * 載せると出て、マウスもフォーカスも外れると隠れる。キーやコマンドで出したときは、一度入って外れるか、
 * ほかを押すまで残す。
 */
export function useAutoHide(ref: RefObject<HTMLElement | null>, panel: SidePanel, drawn: boolean) {
  const latest = useRef(panel);
  latest.current = panel;
  useEffect(() => {
    const root = ref.current;
    if (!root || !panel.overlay) return undefined;
    let timer = 0;
    let inside = false;
    const later = (delay: number, run: () => void) => {
      window.clearTimeout(timer);
      timer = window.setTimeout(run, delay);
    };
    const hideIfLeft = () => {
      if (inside || holdsFocus(root) || window.document.querySelector(PART_OF_PANEL)) return;
      latest.current.close();
    };
    const enter = (event: PointerEvent) => {
      if (event.pointerType !== "mouse") return;
      inside = true;
      // ボタンを押したまま（本文の範囲選択など）通ったときは出さない。
      if (event.buttons === 0) later(SHOW_DELAY, () => latest.current.peek());
      else window.clearTimeout(timer);
    };
    const leave = (event: PointerEvent) => {
      if (event.pointerType !== "mouse") return;
      inside = false;
      later(HIDE_DELAY, hideIfLeft);
    };
    // 押して選んだ・閉じたときは、そのとおりにする（載せたときの動きは取り消す）。
    const pressed = () => window.clearTimeout(timer);
    const focusOut = () => later(HIDE_DELAY, hideIfLeft);
    const outside = (event: PointerEvent) => {
      const target = event.target as Element;
      if (root.contains(target) || target.closest(PART_OF_PANEL)) return;
      latest.current.close();
    };
    root.addEventListener("pointerenter", enter);
    root.addEventListener("pointerleave", leave);
    root.addEventListener("pointerdown", pressed, true);
    root.addEventListener("focusout", focusOut);
    window.addEventListener("pointerdown", outside, true);
    return () => {
      window.clearTimeout(timer);
      root.removeEventListener("pointerenter", enter);
      root.removeEventListener("pointerleave", leave);
      root.removeEventListener("pointerdown", pressed, true);
      root.removeEventListener("focusout", focusOut);
      window.removeEventListener("pointerdown", outside, true);
    };
  }, [ref, panel.overlay, drawn]);
}
