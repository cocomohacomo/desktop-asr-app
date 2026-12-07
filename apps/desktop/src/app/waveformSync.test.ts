import { describe, expect, it } from "vitest";
import { nextWaveformSync } from "./waveformSync.ts";

describe("waveformSync AT-022", () => {
  it("波形スクロール後は明示操作まで本文同期に戻らない", () => {
    let mode = nextWaveformSync("synced", { type: "userScrolledWaveform" });
    expect(mode).toBe("independent");
    // 再生が進んでも（イベント無し）状態は変わらない
    expect(mode).toBe("independent");
    mode = nextWaveformSync(mode, { type: "requestResync" });
    expect(mode).toBe("synced");
  });
});
