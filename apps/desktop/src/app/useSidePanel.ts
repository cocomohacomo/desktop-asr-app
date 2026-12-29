import { useEffect, useState } from "react";
import type { SidePanelTab } from "./editorCommands.ts";
import { getUiPrefs, updateUiPrefs, useUiPrefs } from "./uiPrefs.ts";

/** これより狭い窓では、はじめは閉じ、開いたら本文に重ねる。 */
const NARROW = "(max-width: 900px)";

/** サイドメニューのパネルの開閉と、どれを見せるか。広い窓での開閉は覚え、狭い窓での一時の開閉は覚えない。 */
export function useSidePanel() {
  const { open, tab } = useUiPrefs().sideMenu;
  const [narrow, setNarrow] = useState(() => window.matchMedia(NARROW).matches);
  const [peek, setPeek] = useState(false);
  useEffect(() => {
    const media = window.matchMedia(NARROW);
    const update = () => {
      setNarrow(media.matches);
      setPeek(false);
    };
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);
  const shown = narrow ? peek : open;
  const setOpen = (value: boolean) => {
    if (narrow) setPeek(value);
    else updateUiPrefs({ sideMenu: { open: value } });
  };
  return {
    open: shown,
    overlay: narrow,
    tab,
    show: (next: SidePanelTab) => {
      if (getUiPrefs().sideMenu.tab !== next) updateUiPrefs({ sideMenu: { tab: next } });
      setOpen(true);
    },
    close: () => setOpen(false),
    toggle: () => setOpen(!shown),
  };
}
