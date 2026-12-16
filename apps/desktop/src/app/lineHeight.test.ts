import { describe, expect, it } from "vitest";
import {
  DEFAULT_LINE_HEIGHT,
  MAX_LINE_HEIGHT,
  MIN_LINE_HEIGHT,
  clampLineHeight,
  loadLineHeight,
  saveLineHeight,
} from "./lineHeight.ts";

describe("本文の行間", () => {
  it("既定は 1.5 で、範囲外は端に、0.1 刻みに収める", () => {
    expect(DEFAULT_LINE_HEIGHT).toBe(1.5);
    expect(clampLineHeight(1.64)).toBe(1.6);
    expect(clampLineHeight(0.5)).toBe(MIN_LINE_HEIGHT);
    expect(clampLineHeight(9)).toBe(MAX_LINE_HEIGHT);
    expect(clampLineHeight(Number.NaN)).toBe(DEFAULT_LINE_HEIGHT);
  });

  it("保存した値を読み、空や壊れは既定", () => {
    expect(loadLineHeight({ getItem: () => "1.8" })).toBe(1.8);
    expect(loadLineHeight({ getItem: () => "5" })).toBe(MAX_LINE_HEIGHT);
    expect(loadLineHeight({ getItem: () => null })).toBe(DEFAULT_LINE_HEIGHT);
    expect(loadLineHeight({ getItem: () => "x" })).toBe(DEFAULT_LINE_HEIGHT);
    const saved: string[] = [];
    saveLineHeight(1.73, { setItem: (_key, value) => saved.push(value) });
    expect(saved).toEqual(["1.7"]);
  });
});
