import { describe, expect, it } from "vitest";
import { onTitlebar } from "./windowFrame.ts";

const at = (handled: boolean) =>
  ({ closest: () => (handled ? {} : null) }) as unknown as Element;

describe("タイトルバーをつかむ所", () => {
  it("上の段の、操作の無い所だけ", () => {
    expect(onTitlebar(at(false), 20, 52)).toBe(true);
    expect(onTitlebar(at(true), 20, 52)).toBe(false);
    expect(onTitlebar(at(false), 52, 52)).toBe(false);
  });
});
