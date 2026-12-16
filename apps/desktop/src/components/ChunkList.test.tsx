// R8: 左ペイン（チャンク・発話）の描き方。
import type { DocumentView } from "@desktop-asr/contract";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { loadScenario } from "../backend/mock/scenarios.ts";
import { VIRTUALIZE_CHUNKS_OVER } from "../app/chunkWindow.ts";
import { ChunkList, newChunkPaneMemory } from "./ChunkList.tsx";

const noop = async () => ({ status: "accepted" as const });

const render = (
  document: DocumentView,
  extra: Partial<Parameters<typeof ChunkList>[0]> = {},
) =>
  renderToStaticMarkup(
    <ChunkList
      document={document}
      recognitionLocks={[]}
      onCommand={noop}
      selected={new Set()}
      onSelectedChange={() => {}}
      {...extra}
    />,
  );

const count = (html: string, pattern: RegExp) =>
  (html.match(pattern) ?? []).length;

describe("ChunkList", () => {
  const doc = loadScenario("editing").document;

  it("チャンクはツリーの 1 段目で、閉じていれば発話を描かない", () => {
    const html = render(doc);
    expect(html).toContain('role="tree"');
    expect(count(html, /aria-level="1"/g)).toBe(doc.chunks.length);
    expect(count(html, /aria-level="2"/g)).toBe(0);
  });

  it("今いる発話のチャンクは自動で開く", () => {
    const segment = doc.segments[0]!;
    const html = render(doc, { activeSegmentId: segment.id });
    expect(html).toContain('aria-expanded="true"');
    expect(count(html, /aria-level="2"/g)).toBeGreaterThan(0);
  });

  it("手で閉じた状態と絞り込みを覚えから戻す", () => {
    const segment = doc.segments[0]!;
    const memory = newChunkPaneMemory();
    for (const chunkId of segment.chunkIds) memory.manual.set(chunkId, false);
    memory.filter = "error";
    const html = render(doc, { activeSegmentId: segment.id, memory });
    expect(count(html, /aria-level="2"/g)).toBe(0);
    expect(html).toMatch(/<option value="error" selected="">/);
  });

  it("チャンクが多いときは見える行だけ描く", () => {
    const base = doc.chunks[0]!;
    const many = Array.from(
      { length: VIRTUALIZE_CHUNKS_OVER * 4 },
      (_, i) => ({ ...base, id: `chunk-v${i}`, start: i * 100, end: i * 100 + 100 }),
    );
    const html = render({ ...doc, chunks: many, segments: [] });
    const rows = count(html, /aria-level="1"/g);
    expect(rows).toBeGreaterThan(0);
    expect(rows).toBeLessThan(many.length / 4);
    expect(html).toContain(`全 ${many.length} チャンク`);
  });

  it("録音中は状態を示し、検索の入口を出せる", () => {
    const html = render(doc, { recording: true, onOpenSearch: () => {} });
    expect(html).toContain("録音中");
    expect(html).toContain('aria-label="検索・履歴"');
  });
});
