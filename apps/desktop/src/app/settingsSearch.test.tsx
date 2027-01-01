import { describe, expect, it } from "vitest";
import { matchesWords, nodeText, searchWords } from "./settingsSearch.ts";

describe("設定の検索", () => {
  it("かな・カナ、全角・半角、大文字・小文字を区別しない", () => {
    expect(matchesWords(searchWords("ぼたん"), "ボタンの大きさ")).toBe(true);
    expect(matchesWords(searchWords("ＳＰＡＣＥ"), "Space+←")).toBe(true);
    expect(matchesWords(searchWords("字幕"), "ボタンの大きさ")).toBe(false);
  });

  it("空白で区切った語をすべて含むものだけ", () => {
    expect(matchesWords(searchWords("再生 秒"), "再生中に進む秒数")).toBe(true);
    expect(matchesWords(searchWords("再生　字幕"), "再生中に進む秒数")).toBe(false);
    expect(matchesWords(searchWords(" "), "何でも")).toBe(true);
  });

  it("選択肢の名前も探せる", () => {
    const control = (
      <select defaultValue="dark">
        <option value="light">ライト</option>
        <option value="dark">{"ダーク"}</option>
      </select>
    );
    expect(nodeText(control)).toMatch(/ライト\s+ダーク/);
  });
});
