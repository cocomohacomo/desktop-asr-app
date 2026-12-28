import { afterEach, expect, it, vi } from "vitest";
import { heldOperation, waitForCompositionEnd } from "./heldOperation.ts";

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


it("compositionend が届かなくても上限時間で待機を解く", async () => {
  const composing = { current: true };
  const timedOut = vi.fn(() => {
    composing.current = false;
  });
  await waitForCompositionEnd(
    () => composing.current,
    () => new Promise<void>(() => {}),
    timedOut,
    10,
  );
  expect(composing.current).toBe(false);
  expect(timedOut).toHaveBeenCalledOnce();
});

it("compositionend が届けば時間切れ処理を呼ばない", async () => {
  let finish!: () => void;
  const timedOut = vi.fn();
  const waiting = waitForCompositionEnd(
    () => true,
    () => new Promise<void>((resolve) => {
      finish = resolve;
    }),
    timedOut,
    1_000,
  );
  finish();
  await waiting;
  expect(timedOut).not.toHaveBeenCalled();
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
