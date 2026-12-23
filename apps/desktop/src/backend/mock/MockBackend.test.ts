import type { CoreEvent, StatusView } from "@desktop-asr/contract";
import { describe, expect, it, vi } from "vitest";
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
      "ProjectChanged",
      "BackupsChanged",
      "LeftoversChanged",
      "AppDbBackupsChanged",
      "RecentProjectsChanged",
      "AsrSettingsChanged",
      "VoiceprintsChanged",
      "DictionariesChanged",
      "FeatureStates",
      "KeyBindingsChanged",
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

  it("最初の文字起こしを jobId で止められ、続きから始められる", async () => {
    const backend = createMockBackend("editing");
    let asr: StatusView["asr"] | undefined;
    backend.subscribe((e) => {
      if (e.type === "StatusChanged") asr = e.status.asr;
    });
    await backend.invoke({ type: "StartRecognition" });
    const jobId = asr?.jobId;
    expect(jobId).toBeDefined();
    await expect(
      backend.invoke({ type: "CancelJob", jobId: jobId! }),
    ).resolves.toEqual({ status: "accepted" });
    expect(asr?.state).toBe("cancelling");
    await vi.waitFor(() => expect(asr?.state).toBe("idle"));
    expect(asr?.jobId).toBeUndefined();
    expect(asr?.resumable).toBe(true);
  });

  it("recoveries シナリオで残った録音が一覧される", async () => {
    const backend = createMockBackend("recoveries");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    const changed = events.find((e) => e.type === "RecoveriesChanged");
    expect(changed?.type).toBe("RecoveriesChanged");
    if (changed?.type !== "RecoveriesChanged") return;
    expect(changed.recoveries).toHaveLength(3);
    expect(changed.recoveries.some((r) => r.problem)).toBe(true);
    expect(changed.recoveries.some((r) => r.kind === "edits")).toBe(true);
  });

  it("readOnly シナリオは編集を Locked で拒否する", async () => {
    const backend = createMockBackend("readOnly");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    expect(events.some((e) => e.type === "Notice" && e.code === "readOnly")).toBe(
      true,
    );
    await expect(backend.invoke({ type: "Save" })).resolves.toEqual({
      status: "rejected",
      code: "Locked",
      message: expect.any(String),
    });
    await expect(backend.invoke({ type: "Undo" })).resolves.toEqual({
      status: "rejected",
      code: "Locked",
      message: expect.any(String),
    });
  });

  it("SetAutosaveInterval を受理する", async () => {
    const backend = createMockBackend("editing");
    await expect(
      backend.invoke({ type: "SetAutosaveInterval", minutes: 20 }),
    ).resolves.toEqual({ status: "accepted" });
    await expect(
      backend.invoke({ type: "SetAutosaveInterval", minutes: null }),
    ).resolves.toEqual({ status: "accepted" });
  });

  it("購読直後に再生状態も届く", async () => {
    const backend = createMockBackend("playback");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    expect(events.map((e) => e.type)).toEqual([
      "DocumentSnapshot",
      "UndoStateChanged",
      "StatusChanged",
      "PlaybackStateChanged",
      "ProjectChanged",
      "BackupsChanged",
      "LeftoversChanged",
      "AppDbBackupsChanged",
      "RecentProjectsChanged",
      "AsrSettingsChanged",
      "VoiceprintsChanged",
      "DictionariesChanged",
      "FeatureStates",
      "KeyBindingsChanged",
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
