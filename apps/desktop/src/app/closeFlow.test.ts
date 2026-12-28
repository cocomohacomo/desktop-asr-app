import type { Command, CommandResult, StatusView } from "@desktop-asr/contract";
import { describe, expect, it, vi } from "vitest";
import { idleStatus } from "../backend/mock/scenarios.ts";
import { closeRequestHandler, saveThenClose } from "./closeFlow.ts";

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

describe("closeRequestHandler", () => {
  function setup(commitDrafts: () => Promise<boolean>, blockers: string[] = []) {
    const deps = { close: vi.fn(), confirm: vi.fn(), warn: vi.fn() };
    const request = closeRequestHandler({ ...deps, commitDrafts, blockers: () => [...blockers] });
    return { ...deps, request };
  }

  it("入力を入れられて、妨げが無いときだけ閉じる", async () => {
    const free = setup(async () => true);
    await free.request();
    expect(free.close).toHaveBeenCalledOnce();
    const busy = setup(async () => true, ["録音中です。"]);
    await busy.request();
    expect(busy.close).not.toHaveBeenCalled();
    expect(busy.confirm).toHaveBeenCalledWith(["録音中です。"]);
  });

  it.each([
    ["断られた", async () => false],
    [
      "例外",
      async () => {
        throw new Error("届かない");
      },
    ],
  ])("入力を入れられなければ閉じずに知らせ、もう一度で確かめる: %s", async (_, commit) => {
    const log = vi.spyOn(console, "error").mockImplementation(() => {});
    const { request, close, confirm, warn } = setup(commit);
    await request();
    expect(warn).toHaveBeenCalledOnce();
    expect(confirm).not.toHaveBeenCalled();
    await request();
    expect(confirm).toHaveBeenCalledOnce();
    expect(confirm.mock.calls[0]?.[0][0]).toContain("失われます");
    expect(close).not.toHaveBeenCalled();
    log.mockRestore();
  });

  it("同時に届いた終了要求は先行要求へまとめ、commit を重ねない", async () => {
    let release!: (value: boolean) => void;
    const commit = vi
      .fn()
      .mockImplementationOnce(
        () => new Promise<boolean>((resolve) => {
          release = resolve;
        }),
      )
      .mockResolvedValue(false);
    const { request, warn, confirm } = setup(commit);
    const first = request();
    const concurrent = request();
    await Promise.resolve();
    expect(commit).toHaveBeenCalledOnce();
    release(false);
    await Promise.all([first, concurrent]);
    expect(warn).toHaveBeenCalledOnce();
    expect(confirm).not.toHaveBeenCalled();
    await request();
    expect(commit).toHaveBeenCalledTimes(2);
    expect(confirm).toHaveBeenCalledOnce();
  });

  it("文書に入れる処理が終わらなくても、もう一度閉じれば確かめて終了できる", async () => {
    vi.useFakeTimers();
    try {
      const { request, warn, confirm } = setup(vi.fn(() => new Promise<boolean>(() => {})));
      const first = request();
      await vi.advanceTimersByTimeAsync(4_000);
      expect(warn).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(1_000);
      await first;
      expect(warn).toHaveBeenCalledOnce();
      const second = request();
      await vi.advanceTimersByTimeAsync(5_000);
      await second;
      expect(confirm).toHaveBeenCalledOnce();
      expect(warn).toHaveBeenCalledOnce();
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });

  describe("上限を過ぎた処理が残っているとき", () => {
    /** 呼ばれるたびに、手で終わらせる処理を返す。 */
    function pending() {
      const works: { resolve: (ok: boolean) => void; reject: (e: Error) => void }[] = [];
      const commit = vi.fn(
        () => new Promise<boolean>((resolve, reject) => works.push({ resolve, reject })),
      );
      return { works, commit };
    }

    it("先行処理を待った後も、新しい確定処理には全タイムアウトを与える", async () => {
      vi.useFakeTimers();
      try {
        const { works, commit } = pending();
        const { request, warn, close } = setup(commit);
        const first = request();
        await vi.advanceTimersByTimeAsync(5_000);
        await first;

        const second = request();
        await vi.advanceTimersByTimeAsync(4_500);
        works[0]?.resolve(false);
        await vi.advanceTimersByTimeAsync(0);
        expect(commit).toHaveBeenCalledTimes(2);

        await vi.advanceTimersByTimeAsync(4_999);
        expect(warn).toHaveBeenCalledOnce();
        expect(close).not.toHaveBeenCalled();
        works[1]?.resolve(true);
        await second;
        expect(close).toHaveBeenCalledOnce();
        expect(warn).toHaveBeenCalledOnce();
        expect(vi.getTimerCount()).toBe(0);
      } finally {
        vi.useRealTimers();
      }
    });

    it("終わるまで次の処理を始めず、終わったら残りを入れて閉じる", async () => {
      vi.useFakeTimers();
      try {
        const { works, commit } = pending();
        const { request, warn, confirm, close } = setup(commit);
        const first = request();
        await vi.advanceTimersByTimeAsync(5_000);
        await first;
        expect(warn).toHaveBeenCalledOnce();
        const second = request();
        await vi.advanceTimersByTimeAsync(1_000);
        expect(commit).toHaveBeenCalledOnce();
        works[0]?.resolve(true);
        await vi.advanceTimersByTimeAsync(0);
        expect(commit).toHaveBeenCalledTimes(2);
        expect(close).not.toHaveBeenCalled();
        works[1]?.resolve(true);
        await second;
        expect(close).toHaveBeenCalledOnce();
        expect(confirm).not.toHaveBeenCalled();
        expect(vi.getTimerCount()).toBe(0);
      } finally {
        vi.useRealTimers();
      }
    });

    it("終わらないままなら、二つ目を始めずに確かめる。遅れて終わっても何も起きない", async () => {
      vi.useFakeTimers();
      const log = vi.spyOn(console, "error").mockImplementation(() => {});
      try {
        const { works, commit } = pending();
        const { request, warn, confirm, close } = setup(commit);
        for (let i = 0; i < 2; i += 1) {
          const asked = request();
          await vi.advanceTimersByTimeAsync(5_000);
          await asked;
        }
        expect(commit).toHaveBeenCalledOnce();
        expect(confirm).toHaveBeenCalledOnce();
        works[0]?.reject(new Error("遅れて失敗"));
        await vi.advanceTimersByTimeAsync(0);
        expect(warn).toHaveBeenCalledOnce();
        expect(confirm).toHaveBeenCalledOnce();
        expect(close).not.toHaveBeenCalled();
        // 先の処理が終わった後の要求だけが、新しい確定を開始する。
        const third = request();
        await vi.advanceTimersByTimeAsync(0);
        expect(commit).toHaveBeenCalledTimes(2);
        works[1]?.resolve(true);
        await third;
        expect(commit).toHaveBeenCalledTimes(2);
        expect(close).toHaveBeenCalledOnce();
      } finally {
        log.mockRestore();
        vi.useRealTimers();
      }
    });
  });
});
