import { describe, expect, it } from "vitest";
import {
  DEFAULT_PARTIAL_RATE,
  flowSpeed,
  loadPartialRate,
  typewriterStep,
} from "./typewriter.ts";

describe("typewriterStep", () => {
  it("20 文字/秒で書き足し、使い残した時間を持ち越す", () => {
    expect(typewriterStep("", "本日はよろしくお願いします", 100, 20).text).toBe("本日");
    const step = typewriterStep("本日", "本日はよろしくお願いします", 70, 20);
    expect(step.text).toBe("本日は");
    expect(step.restMs).toBeCloseTo(20);
  });

  it("書き換わっても、出した長さは戻さない", () => {
    expect(typewriterStep("本日わ", "本日はよろしく", 50, 20).text).toBe("本日はよ");
    expect(typewriterStep("本日はよろ", "本日", 50, 20).text).toBe("本日");
  });

  it("溜まったら速めるが、一度にまとめては出さない", () => {
    const target = "あ".repeat(300);
    expect(typewriterStep("", target, 0, 20).text).toBe("");
    // 300 文字を 1.5 秒で出す速さ（200 文字/秒）。
    expect([...typewriterStep("", target, 50, 20).text]).toHaveLength(10);
    expect(flowSpeed(30, 20)).toBe(20);
  });

  it("0 は文字送りなし", () => {
    expect(typewriterStep("", "全部", 0, 0).text).toBe("全部");
  });

  it("保存した速さを読み、不正なら既定", () => {
    expect(loadPartialRate({ getItem: () => "40" })).toBe(40);
    expect(loadPartialRate({ getItem: () => "0" })).toBe(0);
    expect(loadPartialRate({ getItem: () => "7" })).toBe(DEFAULT_PARTIAL_RATE);
    expect(loadPartialRate({ getItem: () => null })).toBe(DEFAULT_PARTIAL_RATE);
  });
});
