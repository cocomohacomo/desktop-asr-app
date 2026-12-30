import { describe, expect, it } from "vitest";
import { diffMiddle, toChangeCsv } from "./changeHistory.ts";

describe("変更履歴", () => {
  it("CSV は BOM と見出しつきで、引用符と改行をエスケープする", () => {
    const csv = toChangeCsv([
      {
        at: "2026-12-18T05:00:00Z",
        author: "佐藤",
        label: "本文編集",
        segments: [{ segmentId: "s1", before: 'あ"い', after: "う,え" }],
        omitted: 2,
      },
      {
        at: "2026-12-18T05:01:00Z",
        author: "鈴木",
        label: "セグメント結合",
        segments: [{ segmentId: "s2", before: "消える" }],
        omitted: 0,
      },
    ]);
    expect(csv.startsWith("\uFEFF日時,編集者,操作,セグメントID,変更前,変更後\r\n")).toBe(true);
    expect(csv).toContain(',佐藤,本文編集,s1,"あ""い","う,え"\r\n');
    expect(csv).toContain("（ほか 2 件のセグメントは省略）");
    expect(csv).toContain(",鈴木,セグメント結合,s2,消える,\r\n");
  });

  it("CSV の編集者名と本文を数式インジェクションから保護する", () => {
    const csv = toChangeCsv([{
      at: "2026-12-18T05:00:00Z",
      author: '=HYPERLINK("https://example.invalid")',
      label: "本文編集",
      segments: [{ segmentId: "s1", before: "安全", after: "=1+1" }],
      omitted: 0,
    }]);
    expect(csv).toContain("'=HYPERLINK");
    expect(csv).toContain(",'=1+1");
  });

  it("差分は共通の先頭と末尾を除いた中央を返す", () => {
    expect(diffMiddle("今日は晴れです", "今日は雨です")).toEqual({
      prefix: "今日は",
      removed: "晴れ",
      added: "雨",
      suffix: "です",
    });
    expect(diffMiddle("同じ", "同じ")).toEqual({ prefix: "同じ", removed: "", added: "", suffix: "" });
  });

  it("差分は絵文字の書記素クラスタを分断しない", () => {
    expect(diffMiddle("前👨‍👩‍👧‍👦後", "前👨‍👩‍👧‍👦猫後")).toEqual({
      prefix: "前👨‍👩‍👧‍👦",
      removed: "",
      added: "猫",
      suffix: "後",
    });
  });
});
