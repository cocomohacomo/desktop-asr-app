import type { DocumentView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { isWholeText, spanTimes } from "./useSelectionLoop.ts";

const document = {
  segments: [
    { id: "1", text: "あいうえ", start: 0, end: 400 },
    { id: "2", text: "かきくけ", start: 500, end: 900 },
    { id: "3", text: "さし", start: 1000, end: 1200 },
  ],
} as unknown as DocumentView;
const span = (a: string, x: number, b: string, y: number) => ({
  start: { segmentId: a, offset: x },
  end: { segmentId: b, offset: y },
});
const locate = (at: { segmentId: string; offset: number }) =>
  Promise.resolve(document.segments.find((s) => s.id === at.segmentId)!.start + at.offset * 100);

describe("選んだ文字の A-B", () => {
  it("文字の始まりから、次の文字の始まりまで", async () => {
    expect(await spanTimes(document, span("1", 1, "1", 3), locate)).toEqual({ a: 100, b: 300 });
  });
  it("発話の終わりまでなら、後ろの無音を入れない", async () => {
    expect(await spanTimes(document, span("1", 2, "2", 4), locate)).toEqual({ a: 200, b: 900 });
  });
  it("時刻の無い文字だけなら、発話の全体", async () => {
    expect(await spanTimes(document, span("2", 1, "2", 2), async () => 500)).toEqual({ a: 500, b: 900 });
    expect(await spanTimes(document, span("2", 1, "2", 2), async () => null)).toBeNull();
  });
  it("すべて選択は対象にしない", () => {
    expect(isWholeText(document, span("1", 0, "3", 2))).toBe(true);
    expect(isWholeText(document, span("1", 0, "3", 1))).toBe(false);
  });
});
