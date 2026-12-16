import { describe, expect, it } from "vitest";
import { loadPref, removeRetiredPrefs, RETIRED_PREF_KEYS, savePref } from "./localPref.ts";

describe("表示の好み", () => {
  it("使わなくなった好みだけを消す", () => {
    const data = new Map<string, string>();
    const storage = {
      getItem: (k: string) => data.get(k) ?? null,
      setItem: (k: string, v: string) => void data.set(k, v),
      removeItem: (k: string) => void data.delete(k),
    };
    for (const key of RETIRED_PREF_KEYS) savePref(key, "x", storage);
    savePref("desktop-asr.timelineZoom", "3", storage);
    removeRetiredPrefs(storage);
    expect(RETIRED_PREF_KEYS.map((k) => loadPref(k, storage))).toEqual(RETIRED_PREF_KEYS.map(() => null));
    expect(loadPref("desktop-asr.timelineZoom", storage)).toBe("3");
  });
});
