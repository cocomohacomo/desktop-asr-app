import type { CoreEvent } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { createMockBackend } from "./MockBackend.ts";

function nextTick(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

describe("MockBackend", () => {
  it("購読直後に文書全体と状態が届く", async () => {
    const backend = createMockBackend("idle");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    const snapshot = events[0];
    expect(snapshot?.type).toBe("DocumentSnapshot");
    if (snapshot?.type !== "DocumentSnapshot") return;
    expect(snapshot.document.chunks).toHaveLength(40);
    expect(snapshot.document.segments).toHaveLength(300);
    expect(snapshot.document.speakers).toHaveLength(3);
    // 確定Segmentは1件以上のChunkと関連し、有効な時間範囲を持つ
    for (const s of snapshot.document.segments) {
      expect(s.chunkIds.length).toBeGreaterThan(0);
      expect(s.start).toBeLessThan(s.end);
    }
    expect(events.map((e) => e.type)).toEqual([
      "DocumentSnapshot",
      "UndoStateChanged",
      "StatusChanged",
      "PlaybackStateChanged",
      "WaveformChanged",
      "ProjectChanged",
      "BackupsChanged",
      "LeftoversChanged",
      "AppDbBackupsChanged",
      "AsrSettingsChanged",
      "VoiceprintsChanged",
      "DictionariesChanged",
      "FeatureStates",
      "BatchChanged",
      "RecognitionLockChanged",
      "RecoveriesChanged",
    ]);
  });

  it("Seek / StartRecognition を受理する", async () => {
    const backend = createMockBackend();
    await expect(
      backend.invoke({ type: "Seek", position: 0 }),
    ).resolves.toEqual({ status: "accepted" });
    await expect(
      backend.invoke({ type: "StartRecognition" }),
    ).resolves.toEqual({ status: "accepted" });
  });

  it("recoveries シナリオで残った録音が一覧される", async () => {
    const backend = createMockBackend("recoveries");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    const changed = events.find((e) => e.type === "RecoveriesChanged");
    expect(changed?.type).toBe("RecoveriesChanged");
    if (changed?.type !== "RecoveriesChanged") return;
    expect(changed.recoveries).toHaveLength(2);
    expect(changed.recoveries.some((r) => r.problem)).toBe(true);
  });

  it("購読直後に再生と波形状態も届く", async () => {
    const backend = createMockBackend("playback");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    expect(events.map((e) => e.type)).toEqual([
      "DocumentSnapshot",
      "UndoStateChanged",
      "StatusChanged",
      "PlaybackStateChanged",
      "WaveformChanged",
      "ProjectChanged",
      "BackupsChanged",
      "LeftoversChanged",
      "AppDbBackupsChanged",
      "AsrSettingsChanged",
      "VoiceprintsChanged",
      "DictionariesChanged",
      "FeatureStates",
      "BatchChanged",
      "RecognitionLockChanged",
      "RecoveriesChanged",
    ]);
  });

  it("Save は受理して保存済み状態にする", async () => {
    const backend = createMockBackend("editing");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    await expect(backend.invoke({ type: "Save" })).resolves.toEqual({
      status: "accepted",
    });
    await nextTick();
    const status = [...events]
      .reverse()
      .find((e) => e.type === "StatusChanged");
    expect(status?.type === "StatusChanged" && status.status.save.state).toBe(
      "saved",
    );
  });
});
