import { describe, expect, it } from "vitest";
import {
  canEnrollVoiceprintFromSegment,
  voiceprintEnrollBlocker,
} from "./voiceprintEligibility.ts";

function segment(
  overrides: Partial<{
    start: number;
    end: number;
    timePrecision: "segment" | "chunk";
    speakerSpans: { from: number; to: number; speakerId: string | null }[];
    locked: boolean;
  }> = {},
) {
  return {
    start: 0,
    end: 4 * 16_000,
    timePrecision: "segment" as const,
    speakerSpans: [{ from: 0, to: 4, speakerId: "speaker-a" }],
    locked: false,
    ...overrides,
  };
}

describe("voiceprint enrollment eligibility", () => {
  it("accepts precise, unlocked, single-speaker audio with at least three seconds", () => {
    expect(canEnrollVoiceprintFromSegment(segment(), 16_000, true, false)).toBe(
      true,
    );
  });

  it("rejects chunk-level timestamps and short utterances", () => {
    expect(
      canEnrollVoiceprintFromSegment(
        segment({ timePrecision: "chunk" }),
        16_000,
        true,
        false,
      ),
    ).toBe(false);
    expect(
      canEnrollVoiceprintFromSegment(
        segment({ end: 2 * 16_000 }),
        16_000,
        true,
        false,
      ),
    ).toBe(false);
  });

  it("rejects mixed and partially unassigned speaker spans", () => {
    expect(
      canEnrollVoiceprintFromSegment(
        segment({
          speakerSpans: [
            { from: 0, to: 2, speakerId: "speaker-a" },
            { from: 2, to: 4, speakerId: "speaker-b" },
          ],
        }),
        16_000,
        true,
        false,
      ),
    ).toBe(false);
    expect(
      canEnrollVoiceprintFromSegment(
        segment({
          speakerSpans: [
            { from: 0, to: 2, speakerId: "speaker-a" },
            { from: 2, to: 4, speakerId: null },
          ],
        }),
        16_000,
        true,
        false,
      ),
    ).toBe(false);
  });

  it("rejects missing audio, read-only documents, locks, and invalid sample rates", () => {
    expect(
      canEnrollVoiceprintFromSegment(segment(), 16_000, false, false),
    ).toBe(false);
    expect(canEnrollVoiceprintFromSegment(segment(), 16_000, true, true)).toBe(
      false,
    );
    expect(
      canEnrollVoiceprintFromSegment(
        segment({ locked: true }),
        16_000,
        true,
        false,
      ),
    ).toBe(false);
    expect(canEnrollVoiceprintFromSegment(segment(), 0, true, false)).toBe(
      false,
    );
  });
});

describe("voiceprintEnrollBlocker", () => {
  const base = {
    start: 0,
    end: 16_000 * 4,
    timePrecision: "segment" as const,
    speakerSpans: [] as {
      from: number;
      to: number;
      speakerId: string | null;
    }[],
    locked: false,
  };
  it("登録できない理由を返す", () => {
    expect(voiceprintEnrollBlocker(base, 16_000, true, false)).toBeNull();
    expect(
      voiceprintEnrollBlocker({ ...base, end: 16_000 }, 16_000, true, false),
    ).toContain("短すぎます（1.0 秒");
    expect(voiceprintEnrollBlocker(base, 16_000, false, false)).toContain(
      "音声がありません",
    );
    expect(voiceprintEnrollBlocker(base, 16_000, true, true)).toContain(
      "読み取り専用",
    );
  });
});
