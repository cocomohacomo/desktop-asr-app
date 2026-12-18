import { describe, expect, it } from "vitest";
import { csvCell } from "./csvSafety.ts";

describe("CSV cell safety", () => {
  it.each(["=1+1", "+SUM(A1:A2)", "-1+1", "@SUM(A1)", "  =HYPERLINK(\"https://example.invalid\")", "\t=1+1", "\r@SUM(A1)"])(
    "数式として解釈される可能性がある先頭を文字列化する: %j",
    (value) => {
      expect(csvCell(value)).toBe(`'${value}`);
    },
  );

  it("通常値は変更せず、CSV の引用規則だけを適用する", () => {
    expect(csvCell("日本語,本文")).toBe('"日本語,本文"');
    expect(csvCell('引用符"あり')).toBe('"引用符""あり"');
    expect(csvCell("普通の本文")).toBe("普通の本文");
  });
});
