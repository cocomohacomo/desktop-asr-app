import type { CoreEvent } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { createMockBackend } from "./MockBackend.ts";

function nextTick(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

describe("MockBackend APP-12/13/14/15", () => {
  it("認識モードのプロジェクト上書きが実際のモードになる（A5）", async () => {
    const backend = createMockBackend("idle");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    await backend.invoke({ type: "SetProjectRecognitionMode", mode: "mix" });
    await nextTick();
    const last = [...events]
      .reverse()
      .find((e) => e.type === "AsrSettingsChanged");
    expect(last?.type === "AsrSettingsChanged" && last.settings).toMatchObject({
      recognitionMode: "auto",
      projectRecognitionMode: "mix",
      effectiveRecognitionMode: "mix",
    });
  });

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
    expect(
      last?.type === "AsrSettingsChanged" && last.settings.recognitionMode,
    ).toBe("separate");
    expect(
      last?.type === "AsrSettingsChanged" && last.settings.recognitionModeNote,
    ).toBeTruthy();
    await expect(
      backend.invoke({
        type: "SetRecognitionOptions",
        mode: null,
        primaryLanguage: "en",
      }),
    ).resolves.toMatchObject({
      status: "rejected",
      code: "FeatureUnavailable",
    });
  });

  it("UpdateDictionaryTerm / DeleteDictionaryTerm は 1 語ずつ変え、重複を拒否する", async () => {
    const backend = createMockBackend("idle");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    const term = {
      term: "御中様",
      reading: null,
      aliases: [],
      boost: null,
      category: "敬称",
    };
    await expect(
      backend.invoke({
        type: "UpdateDictionaryTerm",
        dictionaryId: "dict-common",
        original: "御中",
        term,
      }),
    ).resolves.toEqual({ status: "accepted" });
    await expect(
      backend.invoke({
        type: "UpdateDictionaryTerm",
        dictionaryId: "dict-common",
        original: "株式会社",
        term: { ...term },
      }),
    ).resolves.toMatchObject({ status: "rejected", code: "InvalidSetting" });
    await expect(
      backend.invoke({
        type: "DeleteDictionaryTerm",
        dictionaryId: "dict-common",
        term: "株式会社",
      }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    const last = [...events]
      .reverse()
      .find((e) => e.type === "DictionaryTerms");
    expect(
      last?.type === "DictionaryTerms" && last.terms.map((t) => t.term),
    ).toEqual(["御中様"]);
    await expect(
      backend.invoke({
        type: "DeleteDictionaryTerm",
        dictionaryId: "dict-common",
        term: "株式会社",
      }),
    ).resolves.toMatchObject({ status: "rejected", code: "UnknownItem" });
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
        (e) => e.type === "DictionaryTerms" && e.dictionaryId === "dict-extra",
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

  it("カテゴリの登録・CSV の取り込み・ほかの辞書への移動ができる", async () => {
    const backend = createMockBackend();
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    const lastTerms = (id: string) => {
      const e = [...events].reverse().find((x) => x.type === "DictionaryTerms" && x.dictionaryId === id);
      return e?.type === "DictionaryTerms" ? e : null;
    };
    expect(
      await backend.invoke({ type: "SetDictionaryCategories", dictionaryId: "dict-extra", categories: ["人名"] }),
    ).toEqual({ status: "accepted" });
    await nextTick();
    expect(lastTerms("dict-extra")?.categories).toEqual(["人名"]);
    expect(
      await backend.invoke({
        type: "ImportDictionaryCsv",
        dictionaryId: "dict-extra",
        source: { kind: "text", text: "用語,カテゴリ\nCSV語,人名\n" },
        replace: false,
      }),
    ).toEqual({ status: "accepted" });
    await nextTick();
    expect(lastTerms("dict-extra")?.terms.some((t) => t.term === "CSV語")).toBe(true);
    expect(
      await backend.invoke({
        type: "TransferDictionaryTerms",
        dictionaryId: "dict-extra",
        targetDictionaryId: "dict-common",
        terms: ["CSV語"],
        mode: "move",
      }),
    ).toEqual({ status: "accepted" });
    await nextTick();
    expect(lastTerms("dict-extra")?.terms.some((t) => t.term === "CSV語")).toBe(false);
    expect(events.some((e) => e.type === "Notice" && e.code === "dictionaryTermsTransferred")).toBe(true);
  });
});
