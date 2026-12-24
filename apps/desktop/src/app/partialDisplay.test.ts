import { describe, expect, it } from "vitest";
import { PartialDisplayBuffer } from "./partialDisplay.ts";

describe("PartialDisplayBuffer AT-004", () => {
  it("大量の Partial でも最新 generation だけ残す", () => {
    const buffer = new PartialDisplayBuffer();
    for (let generation = 1; generation <= 200; generation += 1) {
      buffer.push({
        jobId: "j0000000000000001",
        generation,
        anchorAfterSegmentId: null,
        text: `t${generation}`,
        others: [],
      });
    }
    expect(buffer.pending?.generation).toBe(200);
    expect(buffer.pending?.text).toBe("t200");
    const painted = buffer.takeForPaint();
    expect(painted?.generation).toBe(200);
  });

  it("古い generation は上書きしない", () => {
    const buffer = new PartialDisplayBuffer();
    buffer.push({
      jobId: "j0000000000000001",
      generation: 5,
      anchorAfterSegmentId: null,
      text: "new",
      others: [],
    });
    buffer.push({
      jobId: "j0000000000000001",
      generation: 3,
      anchorAfterSegmentId: null,
      text: "old",
      others: [],
    });
    expect(buffer.pending?.text).toBe("new");
  });
});
