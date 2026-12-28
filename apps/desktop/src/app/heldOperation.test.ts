import { afterEach, expect, it, vi } from "vitest";
import { heldOperation } from "./heldOperation.ts";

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
