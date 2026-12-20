import type { DictionaryTerm } from "@desktop-asr/contract";
import { describe, expect, it, vi } from "vitest";
import { saveDictionaryGrid } from "../app/dictionaryBulkSave.ts";

const terms: DictionaryTerm[] = [{ term: "議事録", reading: null, aliases: [], boost: null, category: null }];

function callbacks() {
  return {
    setSaving: vi.fn(),
    setProblem: vi.fn(),
    onClose: vi.fn(),
  };
}

describe("DictionaryBulkGrid save lifecycle", () => {
  it("成功したときだけ閉じ、saving を必ず解除する", async () => {
    const c = callbacks();
    const onSave = vi.fn(async () => null);
    await saveDictionaryGrid(terms, onSave, c.setSaving, c.setProblem, c.onClose);
    expect(onSave).toHaveBeenCalledWith(terms);
    expect(c.setSaving.mock.calls).toEqual([[true], [false]]);
    expect(c.setProblem).toHaveBeenCalledWith(null);
    expect(c.onClose).toHaveBeenCalledOnce();
  });

  it("Core が拒否メッセージを返したときは閉じずに入力可能状態へ戻す", async () => {
    const c = callbacks();
    await saveDictionaryGrid(terms, async () => "入力が不正です", c.setSaving, c.setProblem, c.onClose);
    expect(c.setProblem).toHaveBeenCalledWith("入力が不正です");
    expect(c.setSaving.mock.calls).toEqual([[true], [false]]);
    expect(c.onClose).not.toHaveBeenCalled();
  });

  it("Promise rejection でもエラーを表示し、saving を解除して閉じない", async () => {
    const c = callbacks();
    await saveDictionaryGrid(terms, async () => { throw new Error("disk full"); }, c.setSaving, c.setProblem, c.onClose);
    expect(c.setProblem).toHaveBeenCalledWith("保存に失敗しました: disk full");
    expect(c.setSaving.mock.calls).toEqual([[true], [false]]);
    expect(c.onClose).not.toHaveBeenCalled();
  });

  it("Error 以外の例外も安全なメッセージへ変換する", async () => {
    const c = callbacks();
    await saveDictionaryGrid(terms, async () => { throw "unexpected"; }, c.setSaving, c.setProblem, c.onClose);
    expect(c.setProblem).toHaveBeenCalledWith("保存に失敗しました。もう一度お試しください。");
    expect(c.setSaving.mock.calls).toEqual([[true], [false]]);
    expect(c.onClose).not.toHaveBeenCalled();
  });
});
