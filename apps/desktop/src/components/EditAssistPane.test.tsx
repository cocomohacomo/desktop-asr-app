// 左ペイン「編集支援」: 今の認識・確認・選んだ発話の操作・話者別 ⇔ チャンク別。
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { loadScenario } from "../backend/mock/scenarios.ts";
import {
  EditAssistPane,
  newEditAssistMemory,
  type EditAssistPaneProps,
} from "./EditAssistPane.tsx";

const doc = loadScenario("editing").document;

const render = (extra: Partial<EditAssistPaneProps> = {}) =>
  renderToStaticMarkup(
    <EditAssistPane
      document={doc}
      partial={null}
      recognitionLocks={[]}
      recording={false}
      asrRunning={false}
      readOnly={false}
      onCommand={async () => ({ status: "accepted" })}
      onCollapse={() => {}}
      onOpenSearch={() => {}}
      selectedSegments={new Set()}
      onSelectedSegmentsChange={() => {}}
      selectedChunks={new Set()}
      onSelectedChunksChange={() => {}}
      activeSegmentId={null}
      onJumpToSegment={() => {}}
      showSpeakers
      onShowSpeakersChange={() => {}}
      termSuggestions={[]}
      onAcceptTerm={() => {}}
      onDismissTerm={() => {}}
      memory={newEditAssistMemory()}
      {...extra}
    />,
  );

describe("EditAssistPane", () => {
  it("既定は話者別で、話者ごとの発話数・話者の表示と管理を出す", () => {
    const html = render();
    expect(html).toMatch(/aria-pressed="true"[^>]*>話者別</);
    for (const speaker of doc.speakers) expect(html).toContain(speaker.name);
    expect(html).toContain("本文に話者を表示");
    expect(html).toContain("話者を管理");
    expect(html).toContain("今の認識");
  });

  it("発話を選ぶと結合・試聴・声紋登録・話者の変更を出す", () => {
    const html = render({
      selectedSegments: new Set([doc.segments[0]!.id, doc.segments[1]!.id]),
    });
    expect(html).toContain("2 件の発話を選択");
    for (const label of ["結合", "試聴", "声紋登録", "話者を変更"]) {
      expect(html).toContain(label);
    }
  });

  it("辞書への追加候補を確認に並べる", () => {
    const html = render({
      termSuggestions: [
        {
          id: 1,
          level: "info",
          code: "termSuggested",
          message: "",
          term: "クバネティス",
          wrong: "くばねてぃす",
        },
      ],
    });
    expect(html).toContain("辞書へ「クバネティス」");
    expect(html).toContain("を辞書に追加");
  });
});
