import { describe, expect, it } from "vitest";
import { DEFAULT_UI_PREFS, parseUiPrefs } from "./uiPrefs.ts";
import { appearanceAttrs } from "./appearance.ts";

describe("parseUiPrefs", () => {
  it("壊れた値・無い値は既定", () => {
    expect(parseUiPrefs(null)).toEqual(DEFAULT_UI_PREFS);
    expect(parseUiPrefs("{broken")).toEqual(DEFAULT_UI_PREFS);
  });

  it("範囲外は丸め、知らない選択肢は既定に戻す", () => {
    const prefs = parseUiPrefs(
      JSON.stringify({
        themeMode: "dark",
        darkTheme: "neon",
        bodySize: 99,
        copy: { time: "range", speaker: false },
        assist: { rewindSec: -3 },
        subtitle: { maxLines: 9 },
      }),
    );
    expect(prefs.themeMode).toBe("dark");
    expect(prefs.darkTheme).toBe(DEFAULT_UI_PREFS.darkTheme);
    expect(prefs.bodySize).toBe(28);
    expect(prefs.copy).toMatchObject({ time: "range", speaker: false });
    expect(prefs.assist.rewindSec).toBe(0);
    expect(prefs.subtitle.maxLines).toBe(3);
  });

  it("ボタンの大きさは中が既定で、倍率を画面に渡す", () => {
    const scale = (raw: string) => appearanceAttrs(parseUiPrefs(raw)).vars["--icon-scale"];
    expect(scale("{}")).toBe("1.5");
    expect(scale('{"buttonSize":"small"}')).toBe("1");
    expect(scale('{"buttonSize":"large"}')).toBe("2");
    expect(scale('{"buttonSize":"huge","iconSize":"small"}')).toBe("1.5");
  });

  it("テーマは明るさに合わせて選ぶ", () => {
    const dark = appearanceAttrs({ ...DEFAULT_UI_PREFS, themeMode: "dark", darkTheme: "midnight" }, false);
    expect(dark).toMatchObject({ theme: "dark", palette: "midnight" });
    const light = appearanceAttrs({ ...DEFAULT_UI_PREFS, themeMode: "light", lightTheme: "sepia" }, true);
    expect(light).toMatchObject({ theme: "light", palette: "sepia" });
  });
});
