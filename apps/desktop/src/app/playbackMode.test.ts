import { describe, expect, it } from "vitest";
import { nextPlaybackMode, playbackUiMode } from "./playbackMode.ts";

describe("playbackMode", () => {
  it("使えるモードだけを順に回す（チャンクループは準備中なので飛ばす）", () => {
    expect(nextPlaybackMode("stop")).toBe("segmentLoop");
    expect(nextPlaybackMode("segmentLoop")).toBe("stop");
  });

  it("チャンクループが使えるときは 3 つを回す", () => {
    const all = new Set(["segmentLoop", "chunkLoop", "stop"] as const);
    expect(nextPlaybackMode("segmentLoop", all)).toBe("chunkLoop");
    expect(nextPlaybackMode("chunkLoop", all)).toBe("stop");
    expect(nextPlaybackMode("stop", all)).toBe("segmentLoop");
  });

  it("契約の状態からボタンのモードを求める", () => {
    expect(playbackUiMode("segmentLoop")).toBe("segmentLoop");
    expect(playbackUiMode(undefined)).toBe("stop");
    expect(playbackUiMode("stop")).toBe("stop");
  });
});
