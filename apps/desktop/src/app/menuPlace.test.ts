import { describe, expect, it } from "vitest";
import { menuPlace } from "./menuPlace.ts";

const view = { width: 1280, height: 800 };
const menu = { width: 340, height: 580 };

describe("menuPlace", () => {
  it("下に入れば押した所の下、入らなければ上に出す", () => {
    expect(menuPlace({ x: 300, y: 100 }, menu, view)).toEqual({ left: 300, top: 104 });
    expect(menuPlace({ x: 300, y: 760 }, menu, view)).toEqual({ left: 300, top: 156 });
  });

  it("どこを押しても、全体が窓の中に収まる", () => {
    for (const size of [view, { width: 360, height: 620 }]) {
      for (let y = 0; y <= size.height; y += 20) {
        const { left, top } = menuPlace({ x: size.width - 1, y }, menu, size);
        expect(left).toBeGreaterThanOrEqual(8);
        expect(top).toBeGreaterThanOrEqual(8);
        expect(left + menu.width).toBeLessThanOrEqual(size.width - 8);
        expect(top + menu.height).toBeLessThanOrEqual(size.height - 8);
      }
    }
  });
});
