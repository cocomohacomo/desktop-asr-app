import { useEffect, useState } from "react";
import { getUiPrefs, updateUiPrefs, useUiPrefs } from "./uiPrefs.ts";

/** これより狭い窓では、はじめは畳み、広げたら本文に重ねる。 */
const NARROW = "(max-width: 760px)";

/** 左のサイドバーの開閉。広い窓での選択は覚え、狭い窓での一時の開閉は覚えない。 */
export function useSidebar() {
  const { open } = useUiPrefs().sidebar;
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
  return {
    open: narrow ? peek : open,
    overlay: narrow && peek,
    toggle: () => {
      if (narrow) setPeek((v) => !v);
      else updateUiPrefs({ sidebar: { open: !getUiPrefs().sidebar.open } });
    },
    dismiss: () => setPeek(false),
  };
}
