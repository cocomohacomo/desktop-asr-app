import { describe, expect, it, vi } from "vitest";
import { sharedSubscription } from "./sharedSubscription.ts";

function source(joinAfterFirst: boolean) {
  const opened: { send: (message: string) => void; close: () => void }[] = [];
  const subscribe = sharedSubscription<string>(
    (send) => {
      const close = vi.fn();
      opened.push({ send, close });
      return close;
    },
    { joinAfterFirst },
  );
  return { opened, subscribe };
}

describe("sharedSubscription", () => {
  it("購読を 1 本にまとめ、最後の部品が外れたら閉じる", () => {
    const { opened, subscribe } = source(true);
    const a = vi.fn();
    const b = vi.fn();
    const stopA = subscribe(a);
    opened[0]!.send("1");
    const stopB = subscribe(b);
    opened[0]!.send("2");
    expect(opened).toHaveLength(1);
    expect(a.mock.calls).toEqual([["1"], ["2"]]);
    expect(b.mock.calls).toEqual([["2"]]);
    stopA();
    stopA();
    expect(opened[0]!.close).not.toHaveBeenCalled();
    stopB();
    expect(opened[0]!.close).toHaveBeenCalledTimes(1);
    subscribe(a);
    expect(opened).toHaveLength(2);
  });

  it("最初の知らせが届いた後の部品には、新しい購読を開く", () => {
    const { opened, subscribe } = source(false);
    const a = vi.fn();
    const b = vi.fn();
    const late = vi.fn();
    subscribe(a);
    subscribe(b);
    expect(opened).toHaveLength(1);
    opened[0]!.send("文書");
    const stopLate = subscribe(late);
    expect(opened).toHaveLength(2);
    opened[1]!.send("文書");
    expect(a).toHaveBeenCalledTimes(1);
    expect(b).toHaveBeenCalledTimes(1);
    expect(late).toHaveBeenCalledTimes(1);
    stopLate();
    expect(opened[1]!.close).toHaveBeenCalledTimes(1);
    expect(opened[0]!.close).not.toHaveBeenCalled();
  });

  it("1 つの部品が失敗しても、ほかの部品には届く", () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    const { opened, subscribe } = source(true);
    const b = vi.fn();
    subscribe(() => {
      throw new Error("x");
    });
    subscribe(b);
    opened[0]!.send("1");
    expect(b).toHaveBeenCalledWith("1");
    error.mockRestore();
  });
});
