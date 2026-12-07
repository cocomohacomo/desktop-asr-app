import { describe, expect, it } from "vitest";
import { applyTextOps, graphemes } from "./textOps.ts";

describe("textOps", () => {
  it("書記素オフセットで置換できる", () => {
    const text = "本日はですね";
    const next = applyTextOps(text, "s1", [
      {
        kind: "replace",
        range: {
          start: { segmentId: "s1", offset: 3 },
          end: { segmentId: "s1", offset: 6 },
        },
        text: "です",
      },
    ]);
    expect(next).toBe("本日はです");
    expect(graphemes(text)).toHaveLength(6);
  });
});
