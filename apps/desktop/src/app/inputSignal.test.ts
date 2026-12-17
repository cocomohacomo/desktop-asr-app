import { describe, expect, it } from "vitest";
import { SIGNAL_HOLD_MS, hasSignal, levelFraction, signalState } from "./inputLevel.ts";

describe("PC の音が出ているか", () => {
  it("-50 dBFS を超えたチャンネルがあれば音あり", () => {
    expect(hasSignal([levelFraction(-70), levelFraction(-40)])).toBe(true);
    expect(hasSignal([levelFraction(-70), levelFraction(-55)])).toBe(false);
    expect(hasSignal([])).toBe(false);
  });

  it("話の切れ目では音ありのまま、止まって保持時間を過ぎたら無音", () => {
    expect(signalState(null, null, 1000)).toBe("waiting");
    expect(signalState(1000, 500, 1000 + SIGNAL_HOLD_MS)).toBe("sound");
    expect(signalState(1000, 500, 1001 + SIGNAL_HOLD_MS)).toBe("silent");
    expect(signalState(null, 500, 3000)).toBe("silent");
  });
});
