import { afterEach, expect, it, vi } from "vitest";
import { Composition, heldOperation, plainKey } from "./heldOperation.ts";

afterEach(() => vi.restoreAllMocks());

it("操作が例外で終わっても、変換を待ってから入力を戻せる", async () => {
  const log = vi.spyOn(console, "error").mockImplementation(() => {});
  const holding = { current: false };
  let finish = () => {};
  const running = heldOperation(
    holding,
    async () => {
      throw new Error("届かない");
    },
    () => new Promise<void>((resolve) => (finish = resolve)),
  );
  await Promise.resolve();
  await Promise.resolve();
  expect(holding.current).toBe(true);
  finish();
  expect(await running).toBeNull();
  expect(holding.current).toBe(false);
  expect(log).toHaveBeenCalledOnce();
});

it("終わった操作の結果をそのまま返す", async () => {
  const holding = { current: false };
  const result = await heldOperation(
    holding,
    async () => (holding.current ? "結果" : null),
    async () => {},
  );
  expect(result).toBe("結果");
  expect(holding.current).toBe(false);
});

it("変換が終わるまで何秒でも待ち、途中では打ち切らない", async () => {
  vi.useFakeTimers();
  try {
    const composition = new Composition();
    composition.start();
    const ended = vi.fn();
    const waiting = composition.ended().then(ended);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(ended).not.toHaveBeenCalled();
    expect(composition.active).toBe(true);
    composition.end();
    await waiting;
    expect(ended).toHaveBeenCalledOnce();
    expect(composition.active).toBe(false);
  } finally {
    vi.useRealTimers();
  }
});

it("変換していなければ待たず、終わりの知らせが重なっても次の変換を終わらせない", async () => {
  const composition = new Composition();
  await composition.ended();
  composition.start();
  composition.end();
  composition.end();
  await composition.ended();
  composition.start();
  expect(composition.active).toBe(true);
});

it("変換に使われなかったキーだけを、変換が終わった印とみなす", () => {
  expect(plainKey({ isComposing: false, keyCode: 65 })).toBe(true);
  expect(plainKey({ isComposing: true, keyCode: 65 })).toBe(false);
  expect(plainKey({ isComposing: false, keyCode: 229 })).toBe(false);
});

it("変換完了待ちが reject しても操作結果と holding を返す", async () => {
  const log = vi.spyOn(console, "error").mockImplementation(() => {});
  const holding = { current: false };
  const result = await heldOperation(
    holding,
    async () => "結果",
    async () => {
      throw new Error("composition wait failed");
    },
  );
  expect(result).toBe("結果");
  expect(holding.current).toBe(false);
  expect(log).toHaveBeenCalledOnce();
});
