import { describe, expect, it } from "vitest";
import { selectedText, singleLine } from "./bodyText.ts";

describe("singleLine（貼り付け・ドロップの文字）", () => {
  it("和文の改行は詰め、欧文どうしの改行は空白にする", () => {
    expect(singleLine("今日は\n晴れ")).toBe("今日は晴れ");
    expect(singleLine("hello\nworld")).toBe("hello world");
    expect(singleLine("晴れ\nsunny")).toBe("晴れsunny");
  });

  it("CRLF と空行も 1 行にする", () => {
    expect(singleLine("一\r\n\r\n二\n")).toBe("一二");
    expect(singleLine("\n")).toBe("");
  });
});

describe("selectedText（発話をまたぐ選択の文字）", () => {
  it("選んだ所だけを、画面と同じつなぎ方で返す", () => {
    const segment = (id: string, text: string) =>
      ({ id, text, speakerSpans: [] }) as unknown as Parameters<typeof selectedText>[0][number];
    const segments = [segment("s1", "one two"), segment("s2", "three"), segment("s3", "四五")];
    const span = {
      start: { segmentId: "s1", offset: 4 },
      end: { segmentId: "s3", offset: 1 },
    };
    expect(selectedText(segments, span)).toBe("two three四");
  });

  it("段落をまたぐ所は改行にする（発話の途中・発話の先頭）", () => {
    const segments = [
      { id: "s1", text: "abcd", paragraphStarts: [2], speakerSpans: [] },
      { id: "s2", text: "ef", speakerSpans: [] },
      { id: "s3", text: "gh", paragraph: true, speakerSpans: [] },
    ] as unknown as Parameters<typeof selectedText>[0];
    const at = (segmentId: string, offset: number) => ({ segmentId, offset });
    expect(selectedText(segments, { start: at("s1", 1), end: at("s3", 1) })).toBe("b\ncd ef\ng");
    expect(selectedText(segments, { start: at("s1", 1), end: at("s1", 3) })).toBe("b\nc");
    expect(selectedText(segments, { start: at("s1", 2), end: at("s1", 4) })).toBe("cd");
  });
});
