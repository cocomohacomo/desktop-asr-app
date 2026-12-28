import { afterEach, describe, expect, it, vi } from "vitest";
import { Composition, heldOperation, plainKey, proxyEvents } from "./heldOperation.ts";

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

describe("隠し欄の出来事の順序", () => {
  /** textarea の代わり。出来事を起こす前に、ブラウザがするように中身を変える。 */
  function field() {
    const composition = new Composition();
    const state = { value: "", holding: false };
    const committed: string[] = [];
    const events = proxyEvents(composition, {
      holding: () => state.holding,
      commit: (text) => {
        state.value = "";
        if (text !== "") committed.push(text);
      },
    });
    return {
      composition,
      state,
      committed,
      start: () => events.compositionStart(),
      preedit: (text: string) => {
        state.value = text;
        events.input({ isComposing: true }, state.value);
      },
      input: (text = state.value) => {
        state.value = text;
        events.input({ isComposing: false }, state.value);
      },
      end: () => events.compositionEnd(state.value),
      imeKey: () => events.keyDown({ isComposing: true, keyCode: 229 }, state.value),
      key: () => events.keyDown({ isComposing: false, keyCode: 65 }, state.value),
      blur: () => events.blur(state.value),
    };
  }
  type Field = ReturnType<typeof field>;

  it.each<[string, (f: Field) => void]>([
    ["キー、終わり（Chromium）", (f) => (f.imeKey(), f.end())],
    ["終わり、キー", (f) => (f.end(), f.key())],
    ["終わり、最後の input", (f) => (f.end(), f.input())],
    ["最後の input、終わり、キー（WebKit）", (f) => (f.input(), f.end(), f.key())],
    ["終わりが届かず、次のキー", (f) => f.key()],
    ["次のキーの後に、遅れて終わり", (f) => (f.key(), f.end())],
    ["終わり、フォーカスの移動", (f) => (f.end(), f.blur())],
    ["フォーカスの移動だけ", (f) => f.blur()],
    ["フォーカスの移動の後に、遅れて終わり", (f) => (f.blur(), f.end(), f.input())],
  ])("確定した文字を 1 度だけ渡す: %s", (_, finish) => {
    const f = field();
    f.start();
    f.preedit("か");
    f.preedit("会議");
    f.imeKey();
    expect(f.committed).toEqual([]);
    finish(f);
    expect(f.committed).toEqual(["会議"]);
    expect(f.composition.active).toBe(false);
    expect(f.state.value).toBe("");
  });

  it("続けて始まった次の変換を、前の変換と混ぜない", () => {
    const f = field();
    for (const text of ["会議", "資料"]) {
      f.start();
      f.preedit(text);
      f.end();
    }
    f.start();
    f.preedit("よ");
    expect(f.committed).toEqual(["会議", "資料"]);
    expect(f.composition.active).toBe(true);
  });

  it("取り消した変換は何も渡さない", () => {
    const f = field();
    f.start();
    f.preedit("か");
    f.preedit("");
    f.end();
    f.blur();
    expect(f.committed).toEqual([]);
  });

  it("操作を待つ間は欄に溜め、続けて始まった変換が終わるまで待つ", async () => {
    const f = field();
    const holding = {
      get current() {
        return f.state.holding;
      },
      set current(on: boolean) {
        f.state.holding = on;
      },
    };
    let finishOp = () => {};
    const done = vi.fn();
    const running = heldOperation(
      holding,
      () => new Promise<null>((resolve) => (finishOp = () => resolve(null))),
      () => f.composition.ended(),
    ).then(done);
    f.start();
    f.preedit("会議");
    finishOp();
    await Promise.resolve();
    await Promise.resolve();
    f.end();
    f.start();
    f.preedit("会議資料");
    await new Promise((resolve) => setTimeout(resolve));
    expect(done).not.toHaveBeenCalled();
    f.key();
    await running;
    expect(f.committed).toEqual([]);
    expect(f.state.value).toBe("会議資料");
  });
});
