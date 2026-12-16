import { describe, expect, it } from "vitest";
import { nextTrapIndex } from "./focusTrap.ts";

describe("nextTrapIndex", () => {
  it("端で反対の端へ回し、途中は既定に任せる", () => {
    expect(nextTrapIndex(2, 3, false)).toBe(0);
    expect(nextTrapIndex(0, 3, true)).toBe(2);
    expect(nextTrapIndex(1, 3, false)).toBeNull();
  });

  it("中に無ければ先頭（Shift なら末尾）、項目が無ければ何もしない", () => {
    expect(nextTrapIndex(-1, 3, false)).toBe(0);
    expect(nextTrapIndex(-1, 3, true)).toBe(2);
    expect(nextTrapIndex(-1, 0, false)).toBeNull();
  });
});
