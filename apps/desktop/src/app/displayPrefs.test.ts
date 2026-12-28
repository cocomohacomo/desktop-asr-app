import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

/** 保存先を 1 つ用意して、その上で読み込み直す。 */
async function onDevice() {
  const items = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => void items.set(key, value),
  });
  vi.resetModules();
  return {
    display: await import("./displayPrefs.ts"),
    prefs: await import("./uiPrefs.ts"),
    line: await import("./lineHeight.ts"),
  };
}

describe("表示の好みの書き出しと取り込み", () => {
  beforeEach(() => vi.resetModules());
  afterEach(() => vi.unstubAllGlobals());

  it("書き出した内容を別の PC で取り込むと同じになり、集中モードは移さない", async () => {
    const from = await onDevice();
    from.prefs.updateUiPrefs({ bodySize: 21, darkTheme: "midnight", focusMode: true });
    from.line.saveLineHeight(2);
    const file = from.display.exportDisplaySettings();
    expect(file).not.toContain("focusMode");

    const to = await onDevice();
    expect(to.prefs.getUiPrefs().bodySize).not.toBe(21);
    to.display.importDisplaySettings(file);
    expect(to.prefs.getUiPrefs()).toMatchObject({
      bodySize: 21,
      darkTheme: "midnight",
      focusMode: false,
    });
    expect(to.line.loadLineHeight()).toBe(2);
    expect(to.display.exportDisplaySettings()).toBe(file);
  });

  it("壊れた内容・範囲の外の値では壊れない", async () => {
    const { display, prefs } = await onDevice();
    const before = display.exportDisplaySettings();
    for (const raw of ["not json", "null", "3", '{"partialRate":7,"lineHeight":"x","ui":5}']) {
      display.importDisplaySettings(raw);
      expect(display.exportDisplaySettings()).toBe(before);
    }
    display.importDisplaySettings('{"ui":{"bodySize":999,"uiFont":"?"}}');
    expect(prefs.getUiPrefs().bodySize).toBe(prefs.BODY_SIZE_MAX);
  });
});
