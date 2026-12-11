import type { AudioInspectionView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { canImport, formatBytes, suggestedProjectName } from "./importFlow.ts";

const view = (verdict: AudioInspectionView["verdict"]): AudioInspectionView => ({
  path: "a.wav",
  fileName: "a.wav",
  verdict,
  format: "WAV",
  sampleRate: null,
  channels: null,
  frames: null,
  sizeBytes: null,
  message: null,
});

describe("importFlow", () => {
  it("デコードを確認できたものだけ取り込みに進める", () => {
    expect(canImport(view("supported"))).toBe(true);
    expect(canImport(view("environmentDependent"))).toBe(true);
    expect(canImport(view("unsupported"))).toBe(false);
    expect(canImport(view("broken"))).toBe(false);
    expect(canImport(view("unreadable"))).toBe(false);
    expect(canImport(null)).toBe(false);
  });

  it("作る .vdoc の名前とサイズの表示", () => {
    expect(suggestedProjectName("公開講座_収録.wav")).toBe("公開講座_収録.vdoc");
    expect(suggestedProjectName("noext")).toBe("noext.vdoc");
    expect(suggestedProjectName(".wav")).toBe(".wav.vdoc");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(25_344_000)).toBe("24.2 MB");
  });
});
