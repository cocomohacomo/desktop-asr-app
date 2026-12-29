import type { CoreEvent } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { createMockBackend } from "./MockBackend.ts";

function nextTick(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

describe("MockBackend APP-06/08/17", () => {
  it("未保存の CloseProject は UnsavedChanges", async () => {
    const backend = createMockBackend("editing");
    await expect(backend.invoke({ type: "CloseProject" })).resolves.toEqual({
      status: "rejected",
      code: "UnsavedChanges",
      message: expect.any(String),
    });
    await expect(
      backend.invoke({ type: "CloseProject", discardUnsaved: true }),
    ).resolves.toEqual({ status: "accepted" });
  });

  it("パス未設定の Save は SaveLocationRequired", async () => {
    const backend = createMockBackend("home");
    await backend.invoke({ type: "NewProject", discardUnsaved: true });
    await expect(backend.invoke({ type: "Save" })).resolves.toEqual({
      status: "rejected",
      code: "SaveLocationRequired",
      message: expect.any(String),
    });
    await expect(
      backend.invoke({
        type: "SaveAs",
        path: "C:/Users/mock/Documents/新規.vdoc",
      }),
    ).resolves.toEqual({ status: "accepted" });
  });

  it("RenameProject は未保存の変更を残して名前だけを変え、使えない名前を断る", async () => {
    const backend = createMockBackend("editing");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    await expect(backend.invoke({ type: "RenameProject", name: "a/b" })).resolves.toMatchObject({
      status: "rejected",
      code: "InvalidSetting",
    });
    await backend.invoke({ type: "RenameProject", name: "定例会議.vdoc" });
    await nextTick();
    const last = events.filter((e) => e.type === "ProjectChanged").at(-1);
    expect(last).toMatchObject({
      project: { path: "C:/Users/mock/Documents/定例会議.vdoc", name: "定例会議.vdoc", dirty: true },
    });
  });

  it("saveFailed シナリオは Notice saveFailed を出す", async () => {
    const backend = createMockBackend("saveFailed");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    await backend.invoke({ type: "Save" });
    await nextTick();
    expect(
      events.some(
        (e) => e.type === "Notice" && e.code === "saveFailed",
      ),
    ).toBe(true);
  });

  it("検証済み leftover を回収できる", async () => {
    const backend = createMockBackend("leftovers");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    await expect(
      backend.invoke({
        type: "RecoverLeftover",
        leftoverId: "left-ok-1",
        discardUnsaved: true,
      }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    const leftovers = [...events]
      .reverse()
      .find((e) => e.type === "LeftoversChanged");
    expect(
      leftovers?.type === "LeftoversChanged" &&
        leftovers.leftovers.every((l) => l.id !== "left-ok-1"),
    ).toBe(true);
  });
});
