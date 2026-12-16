import type { ChunkView, SegmentView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import {
  chunkProgress,
  excerpt,
  liveChunkId,
  partialTail,
  segmentsByChunk,
} from "./chunkFeedback.ts";

const chunk = (id: string, state: ChunkView["state"]): ChunkView => ({
  id,
  start: 0,
  end: 1,
  state,
  representativeSpeaker: { kind: "unknown" },
});
const segment = (id: string, chunkIds: string[]) =>
  ({ id, chunkIds }) as unknown as SegmentView;

describe("チャンク・発話のフィードバック", () => {
  it("発話をチャンクごとにまとめる（またぐ発話は両方に入る）", () => {
    const map = segmentsByChunk([
      segment("s1", ["c1"]),
      segment("s2", ["c1", "c2"]),
      segment("s3", ["c2"]),
    ]);
    expect(map.get("c1")?.map((s) => s.id)).toEqual(["s1", "s2"]);
    expect(map.get("c2")?.map((s) => s.id)).toEqual(["s2", "s3"]);
  });

  it("認識の進みを数える", () => {
    const p = chunkProgress([
      chunk("a", "recognized"),
      chunk("b", "recognizing"),
      chunk("c", "error"),
      chunk("d", "recognized"),
    ]);
    expect(p).toMatchObject({
      total: 4,
      recognized: 2,
      recognizing: 1,
      error: 1,
    });
    expect(p.ratio).toBe(0.5);
    expect(chunkProgress([]).ratio).toBe(0);
  });

  it("録音中は最後、そうでなければ最初の認識中のチャンク", () => {
    const list = [chunk("a", "recognizing"), chunk("b", "unrecognized")];
    expect(liveChunkId(list, true)).toBe("b");
    expect(liveChunkId(list, false)).toBe("a");
    expect(liveChunkId([chunk("a", "recognized")], false)).toBeNull();
  });

  it("抜粋と認識途中の末尾", () => {
    expect(excerpt("  あ  い ", 10)).toBe("あ い");
    expect(excerpt("あいうえおかきくけこ", 5)).toBe("あいうえ…");
    expect(partialTail("あいうえおかきくけこ", 5)).toBe("…きくけこ");
  });
});
