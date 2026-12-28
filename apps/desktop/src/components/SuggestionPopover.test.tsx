import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { SuggestionRows } from "./SuggestionPopover.tsx";

const suggestions = [
  { id: "1", kind: "correction" as const, from: 0, to: 1, replacement: "会議" },
];
const show = (disabledReason?: string) =>
  renderToStaticMarkup(
    <SuggestionRows
      suggestions={suggestions}
      disabledReason={disabledReason}
      onApply={() => {}}
      onDismiss={() => {}}
    />,
  );

describe("SuggestionRows", () => {
  it("編集できないときは採用も取り下げもできず、理由を出す", () => {
    const html = show("いまは編集できません");
    expect(html.match(/disabled=""/g)).toHaveLength(2);
    expect(html).toContain('title="いまは編集できません"');
  });
  it("編集できるときは押せる", () => {
    expect(show()).not.toContain("disabled");
  });
});
