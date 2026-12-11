import { describe, expect, it } from "vitest";
import { SETTINGS_MAP } from "./settingsMap.ts";

describe("settingsMap", () => {
  it("設定ごとに入口は 1 つ", () => {
    const names = SETTINGS_MAP.map((s) => s.name);
    expect(new Set(names).size).toBe(names.length);
  });

  it("範囲と保存先が対応する", () => {
    for (const s of SETTINGS_MAP) {
      if (s.scope === "プロジェクト") expect(s.storedIn).toMatch(".vdoc");
      if (s.scope === "アプリ共通") expect(s.storedIn).not.toMatch(".vdoc");
    }
  });

  it("認識設定ペインの行は節の見出しで範囲を示す（C2）", () => {
    for (const s of SETTINGS_MAP) {
      if (!s.where.startsWith("編集画面 › 認識設定 › ")) continue;
      expect(s.target).toEqual({ kind: "asrPane" });
      if (s.scope === "プロジェクト")
        expect(s.where).toMatch("このプロジェクト");
    }
    expect(SETTINGS_MAP.find((s) => s.name === "辞書と用語")?.target).toEqual({
      kind: "library",
      tab: "dictionaries",
    });
  });
});
