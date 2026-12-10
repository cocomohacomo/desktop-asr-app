import { describe, expect, it } from "vitest";
import {
  anchoredScrollTop,
  clampWaveformZoom,
  waveformLaneHeight,
} from "./waveformView.ts";

describe("waveform view geometry", () => {
  it("clamps zoom to safe steps", () => {
    expect(clampWaveformZoom(1)).toBe(1);
    expect(clampWaveformZoom(1.13)).toBe(1.25);
    expect(clampWaveformZoom(-2)).toBe(0.5);
    expect(clampWaveformZoom(8)).toBe(4);
    expect(clampWaveformZoom(Number.NaN)).toBe(1);
  });

  it("scales the timeline height without shrinking below the viewport", () => {
    expect(waveformLaneHeight(60, 18, 1, 500)).toBe(1080);
    expect(waveformLaneHeight(60, 18, 2, 500)).toBe(2160);
    expect(waveformLaneHeight(10, 18, 0.5, 500)).toBe(500);
  });

  it("preserves the sample under the pointer during zoom", () => {
    const oldLaneTop = 100;
    const currentScrollTop = 300;
    const pointerViewportY = 180;
    const sampleRatio = 0.4;
    const newLaneHeight = 2400;
    const newLaneTopBeforeScroll = oldLaneTop;
    const nextScrollTop = anchoredScrollTop(
      currentScrollTop,
      oldLaneTop,
      newLaneTopBeforeScroll,
      sampleRatio,
      newLaneHeight,
      pointerViewportY,
    );
    const actualViewportY =
      newLaneTopBeforeScroll - (nextScrollTop - currentScrollTop) +
      sampleRatio * newLaneHeight;
    expect(actualViewportY).toBe(pointerViewportY);
  });
});
