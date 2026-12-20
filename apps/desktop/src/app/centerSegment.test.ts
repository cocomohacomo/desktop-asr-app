import { describe, expect, it } from "vitest";
import { centerSegmentElement } from "./centerSegment.ts";

/** DOM を使わない試験用の最小の要素（高さと scrollIntoView の呼び出しだけ）。 */
function element(height: number) {
  const calls: ScrollIntoViewOptions[] = [];
  const el = {
    getBoundingClientRect: () => ({ height }),
    scrollIntoView: (options: ScrollIntoViewOptions) => calls.push(options),
  } as unknown as HTMLElement;
  return { el, calls };
}

describe("発話を中央へ送る", () => {
  Object.defineProperty(globalThis, "window", {
    configurable: true,
    value: { innerHeight: 800 },
  });
  const scroller = { clientHeight: 500 } as HTMLElement;

  it("ふつうの発話は中央へ", () => {
    const { el, calls } = element(60);
    centerSegmentElement(el, scroller);
    expect(calls[0]).toEqual({ block: "center", behavior: "smooth" });
  });

  it("表示範囲より高い発話は先頭を合わせる", () => {
    const { el, calls } = element(480);
    centerSegmentElement(el, scroller);
    expect(calls[0]?.block).toBe("start");
  });
});
