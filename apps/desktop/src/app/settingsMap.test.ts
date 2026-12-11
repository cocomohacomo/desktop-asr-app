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
});
