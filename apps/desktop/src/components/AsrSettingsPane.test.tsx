// R8: 設定のパネル（基本・詳細の 2 層と 4 つの節）。
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import {
  defaultAsrSettings,
  defaultDictionaries,
  defaultFeatures,
} from "../backend/mock/settingsState.ts";
import { AsrSettingsPane } from "./AsrSettingsPane.tsx";
import { SettingsPanel } from "./SettingsPanel.tsx";

const render = () =>
  renderToStaticMarkup(
    <SettingsPanel onClose={() => {}}>
      <AsrSettingsPane
        settings={defaultAsrSettings(defaultDictionaries())}
        features={defaultFeatures()}
        onCommand={async () => ({ status: "accepted" })}
        partialRate={12}
        onPartialRate={() => {}}
        paneWidths={{ left: 259, right: 400, onPreset: () => {} }}
        onOpenLibrary={() => {}}
      />
    </SettingsPanel>,
  );

describe("AsrSettingsPane", () => {
  it("節は認識・話者と辞書・エンジン・表示", () => {
    const html = render();
    for (const title of ["認識", "話者・辞書", "エンジン", "表示"]) {
      expect(html).toContain(`</svg>${title}</button>`);
    }
    expect(html).toContain('role="dialog"');
    expect(html).toContain('aria-modal="true"');
  });

  it("基本では詳細（ホットワード・共通既定）を出さない", () => {
    const html = render();
    expect(html).toMatch(/aria-pressed="true"[^>]*>基本</);
    expect(html).not.toContain("ホットワード");
    expect(html).not.toContain("共通既定（すべてのプロジェクト）");
    expect(html).toContain("話者ライブラリ");
  });
});
