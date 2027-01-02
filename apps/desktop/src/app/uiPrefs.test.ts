import { describe, expect, it } from "vitest";
import { DEFAULT_UI_PREFS, parseUiPrefs, sideWidth } from "./uiPrefs.ts";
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

  it("前の既定のままのクイックメニューだけを、新しい既定へ移す", () => {
    const old = {
      left: ["home", "save", "undo", "redo", "copyAll"],
      center: ["documentName", "projectInfo", "saveState"],
      right: ["findInText", "exportText", "openSettings"],
    };
    const center = (saved: unknown) => parseUiPrefs(JSON.stringify(saved)).quick.center;
    expect(center({ quick: old })).toEqual(["documentName", "saveState"]);
    expect(center({ quick: { ...old, left: ["home"] } })).toEqual(old.center);
    // 新しい既定になった後に、自分で戻した割り付けは変えない。
    expect(center({ quick: old, quickRev: 2 })).toEqual(old.center);
  });

  it("開いたままにしていたサイドメニューは、ピン留めにする", () => {
    const menu = (saved: unknown) => parseUiPrefs(JSON.stringify({ sideMenu: saved })).sideMenu;
    expect(menu({ open: true })).toMatchObject({ open: true, pinned: true, width: 304 });
    expect(menu({ open: false })).toMatchObject({ pinned: false });
    expect(menu({ open: true, pinned: false, width: 9999 })).toMatchObject({ pinned: false, width: 640 });
  });

  it("「戻る」「進む」の秒数は 1 秒が既定で、前の版の保存にも入る", () => {
    const sec = (assist: unknown) => parseUiPrefs(JSON.stringify({ assist })).assist.seekSec;
    expect(sec({ rewindSec: 3 })).toBe(1);
    expect(sec({ seekSec: 5 })).toBe(5);
    expect(sec({ seekSec: 0 })).toBe(0.1);
  });

  it("サイドメニューのパネルは、覚えた幅が狭くてもカードが 2 列入る幅にする", () => {
    expect(sideWidth(304, "medium")).toBeGreaterThan(sideWidth(304, "small"));
    expect(sideWidth(304, "large")).toBeGreaterThan(sideWidth(304, "medium"));
    expect(sideWidth(500, "large")).toBe(500);
  });

  it("テーマは明るさに合わせて選ぶ", () => {
    const dark = appearanceAttrs({ ...DEFAULT_UI_PREFS, themeMode: "dark", darkTheme: "midnight" }, false);
    expect(dark).toMatchObject({ theme: "dark", palette: "midnight" });
    const light = appearanceAttrs({ ...DEFAULT_UI_PREFS, themeMode: "light", lightTheme: "sepia" }, true);
    expect(light).toMatchObject({ theme: "light", palette: "sepia" });
  });
});
