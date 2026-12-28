import { beforeEach, describe, expect, it, vi } from "vitest";

// Tauri の知らせの登録を、試験から完了させられるようにする。
let finishListen: ((unlisten: () => void) => void) | null = null;
let emit: (() => void) | null = null;
vi.mock("@tauri-apps/api/event", () => ({
  listen: (_name: string, callback: () => void) =>
    new Promise<() => void>((resolve) => {
      emit = callback;
      finishListen = resolve;
    }),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), Channel: class {} }));
vi.mock("@tauri-apps/api/webview", () => ({ getCurrentWebview: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: vi.fn() }));

const { createTauriBackend } = await import("./tauriBackend.ts");

describe("onOpenFiles（REV5-003）", () => {
  beforeEach(() => {
    finishListen = null;
    emit = null;
  });

  it("登録が済んでから溜まった分を取りに行き、その後の知らせも受け取る", async () => {
    const handler = vi.fn();
    const stop = createTauriBackend().onOpenFiles!(handler);
    // 登録が済むまでは呼ばない（このあいだに届いたパスはコアの側に溜まる）。
    expect(handler).not.toHaveBeenCalled();
    const unlisten = vi.fn();
    finishListen!(unlisten);
    await Promise.resolve();
    await Promise.resolve();
    // 登録できた時点で 1 回（溜まった分を取りに行く）。
    expect(handler).toHaveBeenCalledTimes(1);
    emit!();
    expect(handler).toHaveBeenCalledTimes(2);
    stop();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it("登録の前に止めたら呼ばず、登録を外す", async () => {
    const handler = vi.fn();
    const stop = createTauriBackend().onOpenFiles!(handler);
    stop();
    const unlisten = vi.fn();
    finishListen!(unlisten);
    await Promise.resolve();
    await Promise.resolve();
    expect(handler).not.toHaveBeenCalled();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });
});

describe("onCloseRequested", () => {
  it("確認を出す前に、閉じる操作を受け取ったことを本体へ返す", async () => {
    const { invoke } = await import("@tauri-apps/api/core");
    vi.mocked(invoke).mockReset();
    const order: string[] = [];
    vi.mocked(invoke).mockImplementation(async (command) => {
      order.push(command);
    });
    createTauriBackend().onCloseRequested!(() => order.push("handler"));
    emit!();
    expect(order).toEqual(["close_request_received", "handler"]);
  });
});
