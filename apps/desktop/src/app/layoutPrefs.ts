/**
 * 編集画面のペインの幅・開け閉め（§16.20.1, R1）。波形の表示の好みと同じく、この PC に保存する。
 * 自動で畳んだ（狭い窓）ことは保存しない。保存するのは人が選んだ状態だけ。
 */
export type PaneSide = "left" | "right";
export type PanePreset = "narrow" | "standard" | "wide";

export interface LayoutPrefs {
  leftWidth: number;
  rightWidth: number;
  leftCollapsed: boolean;
  rightCollapsed: boolean;
}

/** 幅のプリセット（px）。標準は design/component-handoff のトークンと同じ。 */
export const PANE_PRESETS: Record<PaneSide, Record<PanePreset, number>> = {
  left: { narrow: 220, standard: 259, wide: 340 },
  right: { narrow: 240, standard: 288, wide: 400 },
};

export const PANE_LIMITS: Record<PaneSide, { min: number; max: number }> = {
  left: { min: 200, max: 440 },
  right: { min: 220, max: 520 },
};

export const PRESET_LABEL: Record<PanePreset, string> = {
  narrow: "狭い",
  standard: "標準",
  wide: "広い",
};

/** 中央（本文）の最小幅と、畳んだペインのレールの幅。 */
export const CENTER_MIN_WIDTH = 640;
export const RAIL_WIDTH = 40;

/** キーボードで境界を動かす幅。 */
export const RESIZE_STEP = 16;

export const DEFAULT_LAYOUT_PREFS: LayoutPrefs = {
  leftWidth: PANE_PRESETS.left.standard,
  rightWidth: PANE_PRESETS.right.standard,
  leftCollapsed: false,
  rightCollapsed: false,
};

export function clampPaneWidth(side: PaneSide, width: number): number {
  const { min, max } = PANE_LIMITS[side];
  if (!Number.isFinite(width)) return PANE_PRESETS[side].standard;
  return Math.round(Math.min(max, Math.max(min, width)));
}

/** 今の幅に当たるプリセット（どれでもなければ null）。 */
export function presetOf(side: PaneSide, width: number): PanePreset | null {
  const presets = PANE_PRESETS[side];
  return (
    (Object.keys(presets) as PanePreset[]).find((p) => presets[p] === width) ??
    null
  );
}

/**
 * 窓の幅で開いたままにできないペイン（中央が最小幅を割る）。
 * 先に右（波形）、それでも足りなければ左を畳む。
 */
export function autoCollapse(
  viewport: number,
  prefs: Pick<LayoutPrefs, "leftWidth" | "rightWidth">,
): { left: boolean; right: boolean } {
  const fits = (left: number, right: number) =>
    viewport - left - right >= CENTER_MIN_WIDTH;
  if (fits(prefs.leftWidth, prefs.rightWidth)) {
    return { left: false, right: false };
  }
  if (fits(prefs.leftWidth, RAIL_WIDTH)) return { left: false, right: true };
  return { left: true, right: true };
}

/** キー操作での次の幅（左ペインは → で広がり、右ペインは ← で広がる）。 */
export function resizeByKey(
  side: PaneSide,
  width: number,
  key: string,
): number | null {
  const grow = side === "left" ? "ArrowRight" : "ArrowLeft";
  const shrink = side === "left" ? "ArrowLeft" : "ArrowRight";
  if (key === grow) return width + RESIZE_STEP;
  if (key === shrink) return width - RESIZE_STEP;
  if (key === "Home") return PANE_PRESETS[side].standard;
  if (key === "PageUp") return PANE_LIMITS[side].max;
  if (key === "PageDown") return PANE_LIMITS[side].min;
  return null;
}

const KEY = "desktop-asr.layout";

export function loadLayoutPrefs(
  storage: Pick<Storage, "getItem"> | null = safeStorage(),
): LayoutPrefs {
  try {
    const raw = storage?.getItem(KEY);
    if (!raw) return DEFAULT_LAYOUT_PREFS;
    const value = JSON.parse(raw) as Partial<LayoutPrefs>;
    return {
      leftWidth:
        typeof value.leftWidth === "number"
          ? clampPaneWidth("left", value.leftWidth)
          : DEFAULT_LAYOUT_PREFS.leftWidth,
      rightWidth:
        typeof value.rightWidth === "number"
          ? clampPaneWidth("right", value.rightWidth)
          : DEFAULT_LAYOUT_PREFS.rightWidth,
      leftCollapsed: value.leftCollapsed === true,
      rightCollapsed: value.rightCollapsed === true,
    };
  } catch {
    return DEFAULT_LAYOUT_PREFS;
  }
}

export function saveLayoutPrefs(
  prefs: LayoutPrefs,
  storage: Pick<Storage, "setItem"> | null = safeStorage(),
) {
  try {
    storage?.setItem(KEY, JSON.stringify(prefs));
  } catch {
    // 保存できないときは、この起動の間だけ効く。
  }
}

function safeStorage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}
