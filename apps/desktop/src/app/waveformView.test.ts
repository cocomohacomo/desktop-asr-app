import { describe, expect, it } from "vitest";
import {
  anchoredScrollTop,
  clampWaveformZoom,
  isCurrentWaveformPeakResponse,
  nudgeWaveformRange,
  recognitionWindowPreview,
  segmentHighlights,
  selectionStepSamples,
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


  it("rejects stale or incomplete peak responses and accepts the current generation", () => {
    const lanes = [
      { min: [-0.1, -0.2], max: [0.2, 0.3] },
      { min: [-0.3, -0.4], max: [0.4, 0.5] },
    ];
    expect(isCurrentWaveformPeakResponse(6, 7, lanes, 2)).toBe(false);
    expect(isCurrentWaveformPeakResponse(7, 7, lanes, 2)).toBe(true);
    expect(isCurrentWaveformPeakResponse(7, 7, lanes, 3)).toBe(false);
    expect(isCurrentWaveformPeakResponse(7, 7, [], 2)).toBe(false);
  });

  it("paints a band for each segment span and emphasizes the active one", () => {
    const segments = [
      { id: "a", start: 0, end: 20 },
      { id: "b", start: 20, end: 40 },
      { id: "c", start: 40, end: 60 },
    ];
    const byPosition = segmentHighlights(segments, 60, 15, null);
    expect(byPosition.map((band) => [band.id, band.top, band.height, band.active])).toEqual([
      ["a", 0, (20 / 60) * 100, true],
      ["b", (20 / 60) * 100, (20 / 60) * 100, false],
      ["c", (40 / 60) * 100, (20 / 60) * 100, false],
    ]);
    const bySelection = segmentHighlights(segments, 60, 15, "c");
    expect(bySelection.find((band) => band.active)?.id).toBe("c");
    expect(segmentHighlights(segments, 0, 0, "a")).toEqual([]);
    expect(segmentHighlights([{ id: "empty", start: 4, end: 4 }], 60, 4, null)).toEqual([]);
  });

  it("preserves the sample under the pointer during zoom", () => {
    const currentScrollTop = 300;
    const pointerViewportY = 180;
    const sampleRatio = 0.4;
    const newLaneHeight = 2400;
    const newLaneTopBeforeScroll = 100;
    const nextScrollTop = anchoredScrollTop(
      currentScrollTop,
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

  it("grows a range from the playhead by a zoom-sized step", () => {
    expect(selectionStepSamples(16_000, 1)).toBe(16_000);
    expect(selectionStepSamples(16_000, 0.5)).toBe(32_000);
    expect(selectionStepSamples(16_000, 4)).toBe(4_000);

    expect(nudgeWaveformRange(null, 0, "up", 100, 1_000)).toBeNull();
    expect(nudgeWaveformRange(null, 200, "down", 100, 1_000)).toEqual({
      anchor: 200,
      focus: 300,
    });
    expect(
      nudgeWaveformRange({ anchor: 200, focus: 300 }, 0, "up", 100, 1_000),
    ).toEqual({ anchor: 200, focus: 200 });
  });

  it("pads the recognition window with null at the file edges", () => {
    const edges = [0, 30, 60];
    expect(recognitionWindowPreview(10, 20, 60, edges)).toEqual({
      before: { kind: "audio", start: 0, end: 10 },
      target: { start: 10, end: 20 },
      after: { kind: "audio", start: 20, end: 30 },
    });
    expect(recognitionWindowPreview(0, 12, 60, edges)).toEqual({
      before: { kind: "null" },
      target: { start: 0, end: 12 },
      after: { kind: "audio", start: 12, end: 30 },
    });
    expect(recognitionWindowPreview(40, 60, 60, edges)).toEqual({
      before: { kind: "audio", start: 30, end: 40 },
      target: { start: 40, end: 60 },
      after: { kind: "null" },
    });
    expect(recognitionWindowPreview(4, 4, 60, edges)).toBeNull();
  });
});
