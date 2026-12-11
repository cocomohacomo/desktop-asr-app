import { describe, expect, it } from "vitest";
import {
  DEFAULT_PARTIAL_RATE,
  loadPartialRate,
  typewriterStep,
} from "./typewriter.ts";

describe("typewriterStep", () => {
  it("20 文字/秒で書き足す", () => {
    expect(typewriterStep("", "本日はよろしくお願いします", 100, 20)).toBe(
      "本日",
    );
    expect(typewriterStep("本日", "本日はよろしくお願いします", 50, 20)).toBe(
      "本日は",
    );
  });

  it("書き換わった部分は消して、共通の先頭から書き足す", () => {
    expect(typewriterStep("本日わ", "本日はよろしく", 50, 20)).toBe("本日は");
  });

  it("遅れすぎたら演出を縮めて追いつく", () => {
    const target = "あ".repeat(100);
    expect([...typewriterStep("", target, 0, 20)].length).toBe(100 - 30);
  });

  it("0 は文字送りなし", () => {
    expect(typewriterStep("", "全部", 0, 0)).toBe("全部");
  });

  it("保存した速さを読み、不正なら既定", () => {
    expect(loadPartialRate({ getItem: () => "40" })).toBe(40);
    expect(loadPartialRate({ getItem: () => "0" })).toBe(0);
    expect(loadPartialRate({ getItem: () => "7" })).toBe(DEFAULT_PARTIAL_RATE);
    expect(loadPartialRate({ getItem: () => null })).toBe(DEFAULT_PARTIAL_RATE);
  });
});
