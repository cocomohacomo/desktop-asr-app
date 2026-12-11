import { describe, expect, it } from "vitest";
import { inputModeUsedText } from "./inputModeUsed.ts";

describe("inputModeUsedText", () => {
  it("ライブラリが選んだ扱いを名前で出し、未認識なら出さない", () => {
    expect(inputModeUsedText(null)).toBeNull();
    expect(inputModeUsedText("")).toBeNull();
    expect(inputModeUsedText("separate")).toContain("チャンネル別（separate）");
    expect(inputModeUsedText("array")).toContain("マイクアレイ");
    expect(inputModeUsedText("future")).toContain("future");
  });
});
