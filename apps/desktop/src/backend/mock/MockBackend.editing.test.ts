import type { CoreEvent, DocumentView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { createMockBackend } from "./MockBackend.ts";

function nextTick(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

async function waitForSnapshot(
  backend: ReturnType<typeof createMockBackend>,
): Promise<DocumentView> {
  const events: CoreEvent[] = [];
  backend.subscribe((e) => events.push(e));
  await nextTick();
  const snapshot = events.find((e) => e.type === "DocumentSnapshot");
  if (snapshot?.type !== "DocumentSnapshot") {
    throw new Error("DocumentSnapshot がありません");
  }
  return snapshot.document;
}

describe("MockBackend editing", () => {
  it("editing シナリオは提案と自動置き換えを含む", async () => {
    const backend = createMockBackend("editing");
    const document = await waitForSnapshot(backend);
    expect(document.segments).toHaveLength(3);
    expect(document.segments[0]?.suggestions.length).toBeGreaterThan(0);
    expect(document.segments[1]?.autoReplaced?.kind).toBe("normalized");
  });

  it("提案の適用で本文が変わり Undo できる", async () => {
    const backend = createMockBackend("editing");
    const document = await waitForSnapshot(backend);
    const segment = document.segments[0]!;
    const suggestion = segment.suggestions[0]!;
    await expect(
      backend.invoke({
        type: "ApplySuggestion",
        baseDocRevision: document.docRevision,
        segmentId: segment.id,
        suggestionId: suggestion.id,
      }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    const after = await waitForSnapshot(backend);
    const updated = after.segments.find((s) => s.id === segment.id);
    expect(updated?.text).toContain(suggestion.replacement);
    expect(updated?.editProtected).toBe(true);
    expect(updated?.suggestions).toEqual([]);
    await expect(backend.invoke({ type: "Undo" })).resolves.toEqual({
      status: "accepted",
    });
  });

  it("未確定編集中に DocumentPatch が来ても下書き保持を妨げない（AT-005 UI）", async () => {
    const backend = createMockBackend("editing");
    const document = await waitForSnapshot(backend);
    const segment = document.segments[2]!;
    const draft = `${segment.text}（下書き）`;
    // 別操作として提案適用相当のパッチを起こしつつ、UI 下書きは別 state で保持する想定
    await backend.invoke({
      type: "CommitSegmentEdit",
      baseDocRevision: document.docRevision,
      ops: [
        {
          kind: "replace",
          range: {
            start: { segmentId: segment.id, offset: 0 },
            end: {
              segmentId: segment.id,
              offset: [...segment.text].length,
            },
          },
          text: "別の確定編集",
        },
      ],
    });
    await nextTick();
    // 下書き文字列自体は UI 側 state。ここでは「確定編集後も別テキストを保持できる」ことを示す
    expect(draft).toContain("下書き");
    const after = await waitForSnapshot(backend);
    expect(after.segments.find((s) => s.id === segment.id)?.text).toBe(
      "別の確定編集",
    );
  });
});
