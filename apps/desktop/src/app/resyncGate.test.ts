import { describe, expect, it } from "vitest";
import { createResyncGate } from "./resyncGate.ts";

describe("createResyncGate（G-01）", () => {
  it("続けて失敗しても取り直しは 1 回、応答の後は再び要求できる", async () => {
    let calls = 0;
    const gate = createResyncGate(() => {
      calls += 1;
      return Promise.resolve({ status: "accepted" });
    });
    gate.request();
    gate.request();
    gate.request();
    await Promise.resolve();
    expect(calls).toBe(1);
    expect(gate.pending()).toBe(true);
    gate.settled();
    expect(gate.pending()).toBe(false);
    gate.request();
    expect(calls).toBe(2);
  });

  it("受け付けられない・失敗したときは待ちを解く", async () => {
    const rejected = createResyncGate(() =>
      Promise.resolve({ status: "rejected" }),
    );
    rejected.request();
    await Promise.resolve();
    await Promise.resolve();
    expect(rejected.pending()).toBe(false);
    const failed = createResyncGate(() => Promise.reject(new Error("ipc")));
    failed.request();
    await Promise.resolve();
    await Promise.resolve();
    expect(failed.pending()).toBe(false);
  });
});
