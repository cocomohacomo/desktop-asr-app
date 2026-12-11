import type { CoreEvent } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { createMockBackend } from "./MockBackend.ts";

function nextTick(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

describe("MockBackend APP-12/13/14/15", () => {
  it("SetAsrSettings で AsrSettingsChanged が届く", async () => {
    const backend = createMockBackend("idle");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    await expect(
      backend.invoke({
        type: "SetAsrSettings",
        english: true,
        normalize: null,
        speakers: null,
        suggestTerms: null,
      }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    const last = [...events]
      .reverse()
      .find((e) => e.type === "AsrSettingsChanged");
    expect(
      last?.type === "AsrSettingsChanged" && last.settings.effectiveEnglish,
    ).toBe(true);
  });

  it("SetRecognitionOptions はモードを変え、使えない主言語を拒否する", async () => {
    const backend = createMockBackend("idle");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    await expect(
      backend.invoke({
        type: "SetRecognitionOptions",
        mode: "separate",
        primaryLanguage: null,
      }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    const last = [...events]
      .reverse()
      .find((e) => e.type === "AsrSettingsChanged");
    expect(last?.type === "AsrSettingsChanged" && last.settings.recognitionMode).toBe(
      "separate",
    );
    expect(
      last?.type === "AsrSettingsChanged" && last.settings.recognitionModeNote,
    ).toBeTruthy();
    await expect(
      backend.invoke({ type: "SetRecognitionOptions", mode: null, primaryLanguage: "en" }),
    ).resolves.toMatchObject({ status: "rejected", code: "FeatureUnavailable" });
  });

  it("BackupVoiceprints は短いパスフレーズを拒否する", async () => {
    const backend = createMockBackend();
    await expect(
      backend.invoke({ type: "BackupVoiceprints", passphrase: "short" }),
    ).resolves.toEqual({
      status: "rejected",
      code: "InvalidSetting",
      message: expect.any(String),
    });
  });

  it("辞書語の要求と追加ができる", async () => {
    const backend = createMockBackend();
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    await backend.invoke({
      type: "RequestDictionaryTerms",
      dictionaryId: "dict-extra",
    });
    await nextTick();
    expect(
      events.some(
        (e) =>
          e.type === "DictionaryTerms" && e.dictionaryId === "dict-extra",
      ),
    ).toBe(true);
    await backend.invoke({
      type: "AddDictionaryTerm",
      dictionaryId: "dict-extra",
      term: "新規語",
      alias: null,
    });
    await nextTick();
    const terms = [...events]
      .reverse()
      .find((e) => e.type === "DictionaryTerms");
    expect(
      terms?.type === "DictionaryTerms" &&
        terms.terms.some((t) => t.term === "新規語"),
    ).toBe(true);
  });
});
