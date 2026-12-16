import { useCallback, useEffect, useRef, useState } from "react";
import {
  autoCollapse,
  clampPaneWidth,
  loadLayoutPrefs,
  PANE_PRESETS,
  saveLayoutPrefs,
  type LayoutPrefs,
  type PanePreset,
  type PaneSide,
} from "./layoutPrefs.ts";

export interface PaneLayout {
  leftWidth: number;
  rightWidth: number;
  leftCollapsed: boolean;
  rightCollapsed: boolean;
  setCollapsed: (side: PaneSide, collapsed: boolean) => void;
  toggle: (side: PaneSide) => void;
  /** ドラッグ中（保存しない）。 */
  resize: (side: PaneSide, width: number) => void;
  /** 操作の終わり・プリセット（保存する）。 */
  commit: (side: PaneSide, width: number) => void;
  applyPreset: (side: PaneSide, preset: PanePreset) => void;
}

const widthKey = (side: PaneSide) =>
  side === "left" ? "leftWidth" : "rightWidth";
const collapsedKey = (side: PaneSide) =>
  side === "left" ? "leftCollapsed" : "rightCollapsed";

/**
 * 編集画面のペインの幅・開け閉め（§16.20.1, R1）。
 * 人が選んだ状態は保存し、窓が狭くて畳んだことは保存しない（窓を広げれば戻る）。
 */
export function usePaneLayout(): PaneLayout {
  const [prefs, setPrefs] = useState<LayoutPrefs>(loadLayoutPrefs);
  const [forced, setForced] = useState({ left: false, right: false });
  const prefsRef = useRef(prefs);
  prefsRef.current = prefs;

  const update = useCallback(
    (patch: Partial<LayoutPrefs>, persist: boolean) => {
      setPrefs((current) => {
        const next = { ...current, ...patch };
        if (persist) saveLayoutPrefs(next);
        return next;
      });
    },
    [],
  );

  // 狭い窓では、中央が最小幅を割らないよう右、次に左を畳む（結果が変わったときだけ）。
  const lastAuto = useRef<{ left: boolean; right: boolean } | null>(null);
  useEffect(() => {
    const onResize = () => {
      const next = autoCollapse(window.innerWidth, prefsRef.current);
      const prev = lastAuto.current;
      lastAuto.current = next;
      if (prev && prev.left === next.left && prev.right === next.right) return;
      setForced(next);
    };
    onResize();
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  const leftCollapsed = prefs.leftCollapsed || forced.left;
  const rightCollapsed = prefs.rightCollapsed || forced.right;

  const setCollapsed = useCallback(
    (side: PaneSide, collapsed: boolean) => {
      setForced((f) => ({ ...f, [side]: false }));
      update({ [collapsedKey(side)]: collapsed }, true);
    },
    [update],
  );

  const collapsedRef = useRef({ left: leftCollapsed, right: rightCollapsed });
  collapsedRef.current = { left: leftCollapsed, right: rightCollapsed };
  const toggle = useCallback(
    (side: PaneSide) => setCollapsed(side, !collapsedRef.current[side]),
    [setCollapsed],
  );

  const resize = useCallback(
    (side: PaneSide, width: number) =>
      update({ [widthKey(side)]: clampPaneWidth(side, width) }, false),
    [update],
  );
  const commit = useCallback(
    (side: PaneSide, width: number) =>
      update({ [widthKey(side)]: clampPaneWidth(side, width) }, true),
    [update],
  );
  const applyPreset = useCallback(
    (side: PaneSide, preset: PanePreset) =>
      commit(side, PANE_PRESETS[side][preset]),
    [commit],
  );

  return {
    leftWidth: prefs.leftWidth,
    rightWidth: prefs.rightWidth,
    leftCollapsed,
    rightCollapsed,
    setCollapsed,
    toggle,
    resize,
    commit,
    applyPreset,
  };
}
