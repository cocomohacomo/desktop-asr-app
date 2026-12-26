import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { SpeakerNameEditor } from "./SpeakerNameEditor.tsx";

const show = (initial: string, names: string[]) =>
  renderToStaticMarkup(
    <SpeakerNameEditor
      initial={initial}
      speakers={names.map((name) => ({ id: name, name, role: null, voiceprintId: null }))}
      colors={new Map()}
      onCommit={() => {}}
      onCancel={() => {}}
    />,
  );

describe("SpeakerNameEditor", () => {
  it("話者が 1 人もいなくても選択の一覧を出し、画面のキーボードは開かない", () => {
    const html = show("", []);
    expect(html).toContain('role="listbox"');
    expect(html).toContain("新しい話者「話者 1」");
    expect(html).not.toContain("未割当にする");
    expect(html).toContain('inputMode="none"');
  });

  it("話者がいれば候補と、新しい話者・未割当を並べる", () => {
    const html = show("佐藤", ["佐藤", "鈴木"]);
    for (const label of ["佐藤", "鈴木", "新しい話者「話者 1」", "未割当にする"]) {
      expect(html).toContain(label);
    }
  });
});
