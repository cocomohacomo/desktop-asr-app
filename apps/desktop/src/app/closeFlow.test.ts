import type { Command, CommandResult, StatusView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { idleStatus } from "../backend/mock/scenarios.ts";
import { saveThenClose } from "./closeFlow.ts";

/** 送ったコマンドを記録し、状態を順に進める小さな偽物。 */
function fake(initial: StatusView, saveResult: CommandResult, after: StatusView[]) {
  let status = initial;
  const sent: string[] = [];
  const queue = [...after];
  return {
    sent,
    deps: {
      status: () => status,
      waitFor: async (pred: (s: StatusView) => boolean) => {
        while (!pred(status)) {
          const next = queue.shift();
          if (!next) throw new Error("状態が進みません");
          status = next;
        }
        return status;
      },
      run: async (command: Command): Promise<CommandResult> => {
        sent.push(command.type);
        return { status: "accepted" };
      },
      save: async () => {
        sent.push("Save");
        return saveResult;
      },
    },
  };
}

const withState = (
  recording: StatusView["recording"]["state"],
  save: StatusView["save"]["state"],
): StatusView => ({
  ...idleStatus(),
  recording: { state: recording, persistence: "ok" },
  save: { state: save },
});

describe("saveThenClose", () => {
  it("録音を止めてから保存し、saved に戻るのを待つ", async () => {
    const f = fake(withState("recording", "dirty"), { status: "accepted" }, [
      withState("stopping", "dirty"),
      withState("idle", "dirty"),
      withState("idle", "saving"),
      withState("idle", "saved"),
    ]);
    await expect(saveThenClose(f.deps)).resolves.toEqual({ ok: true });
    expect(f.sent).toEqual(["StopRecording", "Save"]);
  });

  it("前回の保存の失敗が残っていても、今回の結果を待つ", async () => {
    const f = fake(withState("idle", "failed"), { status: "accepted" }, [
      withState("idle", "saving"),
      withState("idle", "saved"),
    ]);
    await expect(saveThenClose(f.deps)).resolves.toEqual({ ok: true });
  });

  it("録音の最後の文字起こしが終わってから保存する", async () => {
    const running = (save: StatusView["save"]["state"]): StatusView => ({
      ...withState("idle", save),
      asr: { state: "running", progress: { kind: "indeterminate" }, resumable: false },
    });
    const f = fake(withState("recording", "dirty"), { status: "accepted" }, [
      running("dirty"),
      withState("idle", "dirty"),
      withState("idle", "saving"),
      // 保存の直後に再認識が始まった: 待って保存し直す。
      running("saved"),
      withState("idle", "dirty"),
      withState("idle", "saving"),
      withState("idle", "saved"),
    ]);
    await expect(saveThenClose(f.deps)).resolves.toEqual({ ok: true });
    expect(f.sent).toEqual(["StopRecording", "Save", "Save"]);
  });

  it("文字起こしが上限までに終わらなければ、そこまでを保存して閉じる", async () => {
    const status: StatusView = {
      ...withState("idle", "saved"),
      asr: { state: "running", progress: { kind: "indeterminate" }, resumable: false },
    };
    const f = fake(status, { status: "accepted" }, []);
    const waitFor = (pred: (s: StatusView) => boolean) =>
      pred(status) ? Promise.resolve(status) : new Promise<StatusView>(() => {});
    await expect(saveThenClose({ ...f.deps, waitFor, finishLimitMs: 5 })).resolves.toEqual({
      ok: true,
    });
    expect(f.sent).toEqual(["Save"]);
  });

  it("保存に失敗したら閉じない", async () => {
    const f = fake(withState("idle", "dirty"), { status: "accepted" }, [
      withState("idle", "saving"),
      withState("idle", "failed"),
    ]);
    const result = await saveThenClose(f.deps);
    expect(result.ok).toBe(false);
    expect(!result.ok && result.message).toContain("保存に失敗");
  });

  it("保存先の選択をやめたら、知らせずに閉じない", async () => {
    const f = fake(
      withState("idle", "dirty"),
      { status: "rejected", code: "SaveLocationRequired", message: "保存先を選んでください" },
      [],
    );
    await expect(saveThenClose(f.deps)).resolves.toEqual({ ok: false, message: null });
  });
});
