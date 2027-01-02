/** テーマ・フォントを画面に当てる（`<html>` の属性と CSS 変数）。 */
import { FONTS, ICON_SIZES, getUiPrefs, subscribeUiPrefs, updateUiPrefs, type UiPrefs } from "./uiPrefs.ts";

const DARK_QUERY = "(prefers-color-scheme: dark)";

function systemDark(): boolean {
  return typeof window !== "undefined" && typeof window.matchMedia === "function"
    ? window.matchMedia(DARK_QUERY).matches
    : false;
}

/** 今の明暗（「OS に合わせる」なら OS の設定）。 */
export function resolvedScheme(prefs: UiPrefs, dark = systemDark()): "light" | "dark" {
  if (prefs.themeMode === "system") return dark ? "dark" : "light";
  return prefs.themeMode;
}

/** ライト・ダークを切り替える（OS に合わせていたら、今の逆に固定する）。 */
export function toggleThemeMode() {
  updateUiPrefs({ themeMode: resolvedScheme(getUiPrefs()) === "dark" ? "light" : "dark" });
}

/** `<html>` に付ける属性と変数。 */
export function appearanceAttrs(prefs: UiPrefs, dark = systemDark()) {
  const scheme = resolvedScheme(prefs, dark);
  const palette = scheme === "dark" ? prefs.darkTheme : prefs.lightTheme;
  const font = (id: string) => FONTS.find((f) => f.id === id)?.stack ?? FONTS[0]!.stack;
  return {
    theme: scheme,
    palette,
    vars: {
      "--type-ui": font(prefs.uiFont),
      "--type-meta": font(prefs.uiFont),
      "--type-heading": font(prefs.uiFont),
      "--type-body": font(prefs.bodyFont),
      "--type-body-size": `${prefs.bodySize}px`,
      "--icon-scale": `${ICON_SIZES.find((s) => s.id === prefs.buttonSize)?.scale ?? 1}`,
      "--quick-label-line": prefs.buttonSize === "small" ? "0px" : "8px",
    } as Record<string, string>,
  };
}

export function applyAppearance(root: HTMLElement = document.documentElement) {
  const attrs = appearanceAttrs(getUiPrefs());
  root.dataset.theme = attrs.theme;
  root.dataset.palette = attrs.palette;
  root.style.colorScheme = attrs.theme;
  for (const [name, value] of Object.entries(attrs.vars)) {
    root.style.setProperty(name, value);
  }
}

/** 起動時に一度。好み・OS の明暗が変わったら当て直す。 */
export function startAppearance() {
  applyAppearance();
  subscribeUiPrefs(() => applyAppearance());
  if (typeof window.matchMedia === "function") {
    window.matchMedia(DARK_QUERY).addEventListener?.("change", () => applyAppearance());
  }
}
