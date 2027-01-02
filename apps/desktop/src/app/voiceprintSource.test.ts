import type { DocumentView, SegmentView, VoiceprintProfileView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { voiceprintOf, voiceprintSegment } from "./voiceprintSource.ts";

const RATE = 16_000;
const seg = (id: string, from: number, to: number, ...speakers: (string | null)[]) =>
  ({
    id,
    start: from * RATE,
    end: to * RATE,
    timePrecision: "segment",
    locked: null,
    speakerSpans: speakers.map((speakerId) => ({ speakerId })),
  }) as unknown as SegmentView;
const doc = (...segments: SegmentView[]) =>
  ({ segments, audio: { sampleRate: RATE } }) as unknown as DocumentView;

describe("voiceprintSegment", () => {
  it("カーソルのあるその人の発話を先に、無ければいちばん長い発話を使う", () => {
    const d = doc(seg("a", 0, 5, "s1"), seg("b", 5, 15, "s1"), seg("c", 15, 40, "s2"));
    expect(voiceprintSegment(d, "s1", "a")?.id).toBe("a");
    expect(voiceprintSegment(d, "s1", "c")?.id).toBe("b");
  });

  it("短い・長すぎる・話者が混ざる発話は使わない", () => {
    const d = doc(seg("a", 0, 2, "s1"), seg("b", 5, 15, "s1", "s2"), seg("c", 20, 200, "s1"));
    expect(voiceprintSegment(d, "s1", "b")).toBeNull();
  });

  it("ほかの人と重なる長い発話より、重ならない発話を選ぶ", () => {
    const d = doc(seg("a", 0, 20, "s1"), seg("b", 10, 12, "s2"), seg("c", 30, 36, "s1"));
    expect(voiceprintSegment(d, "s1", null)?.id).toBe("c");
  });
});

it("声紋と話者は、数字の全角・半角を区別せず名前で対応させる", () => {
  const profiles = [{ id: "p", displayName: "話者１" }] as VoiceprintProfileView[];
  expect(voiceprintOf(profiles, "話者1")?.id).toBe("p");
  expect(voiceprintOf(profiles, "話者2")).toBeUndefined();
});
