// S2-003: 購読の登録・遅れた完了・失敗と作り直し・二重受信の防止。
import { describe, expect, it, vi } from "vitest";
import {
  channelSubscription,
  type ChannelLike,
  type SubscriptionState,
} from "./channelSubscription.ts";

class FakeChannel implements ChannelLike<string> {
  onmessage: (message: string) => void = () => {};
}

function setup() {
  const channels: FakeChannel[] = [];
  const pending: Array<{
    resolve: (id: number) => void;
    reject: (e: unknown) => void;
  }> = [];
  const close = vi.fn(async () => undefined);
  const handler = vi.fn();
  const states: SubscriptionState[] = [];
  const timers: Array<() => void> = [];
  const clearedTimers: unknown[] = [];
  const stop = channelSubscription<string, FakeChannel>({
    channel: () => {
      const c = new FakeChannel();
      channels.push(c);
      return c;
    },
    open: () =>
      new Promise<number>((resolve, reject) =>
        pending.push({ resolve, reject }),
      ),
    close,
    handler,
    retries: 2,
    onState: (s) => states.push(s),
    setTimer: (fn) => {
      timers.push(fn);
      return fn;
    },
    clearTimer: (timer) => clearedTimers.push(timer),
  });
  return { channels, pending, close, handler, states, timers, clearedTimers, stop };
}

const flush = async () => {
  await Promise.resolve();
  await Promise.resolve();
};

describe("channelSubscription", () => {
  it("登録が済んだら ready、解除で外す", async () => {
    const t = setup();
    t.pending[0]!.resolve(7);
    await flush();
    expect(t.states).toEqual(["pending", "ready"]);
    t.channels[0]!.onmessage("a");
    expect(t.handler).toHaveBeenCalledWith("a");
    t.stop();
    expect(t.close).toHaveBeenCalledWith(7);
    t.channels[0]!.onmessage("b");
    expect(t.handler).toHaveBeenCalledTimes(1);
  });

  it("解除の後に登録が済んだら、すぐ外す", async () => {
    const t = setup();
    t.stop();
    t.pending[0]!.resolve(9);
    await flush();
    expect(t.close).toHaveBeenCalledWith(9);
    expect(t.states).not.toContain("ready");
  });

  it("失敗したら作り直し、前のチャンネルのイベントは受けない", async () => {
    const t = setup();
    t.pending[0]!.reject(new Error("x"));
    await flush();
    expect(t.timers).toHaveLength(1);
    t.timers[0]!();
    t.pending[1]!.resolve(3);
    await flush();
    t.channels[0]!.onmessage("old");
    t.channels[1]!.onmessage("new");
    expect(t.handler).toHaveBeenCalledTimes(1);
    expect(t.handler).toHaveBeenCalledWith("new");
    expect(t.states.at(-1)).toBe("ready");
  });

  it("解除時に未実行の再試行タイマーを破棄する", async () => {
    const t = setup();
    t.pending[0]!.reject(new Error("x"));
    await flush();
    expect(t.timers).toHaveLength(1);
    t.stop();
    expect(t.clearedTimers).toEqual([t.timers[0]]);
    t.timers[0]!();
    expect(t.pending).toHaveLength(1);
    expect(t.states.at(-1)).toBe("closed");
  });

  it("回数を使い切ったら failed を知らせる", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    const t = setup();
    for (let i = 0; i < 3; i++) {
      t.pending[i]!.reject(new Error("x"));
      await flush();
      if (i < 2) t.timers[i]!();
    }
    expect(t.states.at(-1)).toBe("failed");
    expect(t.timers).toHaveLength(2);
    error.mockRestore();
  });
});
