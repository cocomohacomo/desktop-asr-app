import { describe, expect, it } from "vitest";
import {
  buildExport,
  clock,
  crc32,
  speakerBlocks,
  toCsv,
  toSpeakerText,
  toSrt,
  toVtt,
} from "./transcriptExport.ts";

const R = 16_000;
const names = new Map([
  ["a", "佐藤"],
  ["b", "鈴木"],
]);
const seg = (id: string, text: string, start: number, end: number, spans: [number, number, string | null][]) => ({
  id,
  text,
  start: start * R,
  end: end * R,
  speakerSpans: spans.map(([from, to, speakerId]) => ({ from, to, speakerId })),
});
const segments = [
  seg("1", "こんにちは。", 0, 2, [[0, 6, "a"]]),
  seg("2", "よろしく。", 2, 3.5, [[0, 5, "a"]]),
  seg("3", "はい、お願いします。", 4, 6, [[0, 3, "b"], [3, 10, "a"]]),
];

describe("transcriptExport", () => {
  it("同じ話者の発話をまとめ、話者が変わると分ける", () => {
    const blocks = speakerBlocks(segments, names);
    expect(blocks.map((b) => [b.speaker, b.text])).toEqual([
      ["佐藤", "こんにちは。よろしく。"],
      ["鈴木", "はい、"],
      ["佐藤", "お願いします。"],
    ]);
  });

  it("範囲選択の中だけを話者つきで写す", () => {
    const blocks = speakerBlocks(segments, names, {
      start: { segmentId: "2", offset: 2 },
      end: { segmentId: "3", offset: 2 },
    });
    expect(toSpeakerText(blocks, R)).toBe("佐藤: しく。\n\n鈴木: はい");
  });

  it("時刻つきのテキスト", () => {
    const text = toSpeakerText(speakerBlocks(segments.slice(0, 1), names), R, {
      speakers: true,
      timestamps: true,
    });
    expect(text).toBe("[00:00:00] 佐藤: こんにちは。");
  });

  it("字幕と CSV の時刻の形", () => {
    expect(clock(3723.5 * R, R, ",")).toBe("01:02:03,500");
    expect(toSrt(segments.slice(0, 1), names, R)).toBe(
      "1\n00:00:00,000 --> 00:00:02,000\n佐藤: こんにちは。\n",
    );
    expect(toVtt(segments.slice(1, 2), names, R)).toContain("00:00:02.000 --> 00:00:03.500\n佐藤: よろしく。");
    const csv = toCsv(segments.slice(2), names, R);
    expect(csv.startsWith("\uFEFF開始,終了,話者,本文\r\n")).toBe(true);
    expect(csv).toContain("00:00:04.000,00:00:06.000,鈴木,はい、");
  });

  it("Word は ZIP（PK）で、本文の XML を含む", () => {
    const bytes = buildExport("docx", {
      title: "会議",
      segments,
      names,
      rate: R,
      options: { speakers: true, timestamps: false },
    });
    expect([bytes[0], bytes[1]]).toEqual([0x50, 0x4b]);
    const text = new TextDecoder().decode(bytes);
    expect(text).toContain("word/document.xml");
    expect(text).toContain("こんにちは。よろしく。");
  });

  it("CRC32 は標準の値", () => {
    expect(crc32(new TextEncoder().encode("123456789"))).toBe(0xcbf43926);
  });
});
