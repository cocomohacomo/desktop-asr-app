import { describe, expect, it } from "vitest";
import {
  autoCollapse,
  clampPaneWidth,
  DEFAULT_LAYOUT_PREFS,
  loadLayoutPrefs,
  presetOf,
  resizeByKey,
  saveLayoutPrefs,
} from "./layoutPrefs.ts";

function memory() {
  const data = new Map<string, string>();
  return {
    getItem: (k: string) => data.get(k) ?? null,
    setItem: (k: string, v: string) => void data.set(k, v),
  };
}

describe("layoutPrefs", () => {
  it("幅は上下限に収める", () => {
    expect(clampPaneWidth("left", 10)).toBe(200);
    expect(clampPaneWidth("right", 9999)).toBe(520);
    expect(clampPaneWidth("left", Number.NaN)).toBe(259);
  });

  it("プリセットを幅から引ける", () => {
    expect(presetOf("left", 259)).toBe("standard");
    expect(presetOf("right", 400)).toBe("wide");
    expect(presetOf("left", 300)).toBeNull();
  });

  it("中央が最小幅を割るときは右、次に左を畳む", () => {
    const prefs = { leftWidth: 259, rightWidth: 288 };
    expect(autoCollapse(1440, prefs)).toEqual({ left: false, right: false });
    expect(autoCollapse(1100, prefs)).toEqual({ left: false, right: true });
    expect(autoCollapse(900, prefs)).toEqual({ left: true, right: true });
  });

  it("保存して読み戻す（壊れた値は既定）", () => {
    const s = memory();
    expect(loadLayoutPrefs(s)).toEqual(DEFAULT_LAYOUT_PREFS);
    saveLayoutPrefs(
      {
        leftWidth: 300,
        rightWidth: 9999,
        leftCollapsed: true,
        rightCollapsed: false,
      },
      s,
    );
    expect(loadLayoutPrefs(s)).toEqual({
      leftWidth: 300,
      rightWidth: 520,
      leftCollapsed: true,
      rightCollapsed: false,
    });
    s.setItem("desktop-asr.layout", "{broken");
    expect(loadLayoutPrefs(s)).toEqual(DEFAULT_LAYOUT_PREFS);
  });
});

describe("resizeByKey", () => {
  it("左は → で、右は ← で広がる。Home で標準幅", () => {
    expect(resizeByKey("left", 259, "ArrowRight")).toBe(275);
    expect(resizeByKey("right", 288, "ArrowLeft")).toBe(304);
    expect(resizeByKey("right", 300, "Home")).toBe(288);
    expect(resizeByKey("left", 259, "a")).toBeNull();
  });
});
