// R8: 設定のパネル（項目は常に表示、4 つの節）。
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import {
  defaultAsrSettings,
  defaultDictionaries,
  defaultFeatures,
} from "../backend/mock/settingsState.ts";
import { AsrSettingsPane } from "./AsrSettingsPane.tsx";
import { SettingsPanel } from "./SettingsPanel.tsx";

const render = (page = false) =>
  renderToStaticMarkup(
    <SettingsPanel onClose={() => {}}>
      <AsrSettingsPane
        page={page}
        settings={defaultAsrSettings(defaultDictionaries())}
        features={defaultFeatures()}
        onCommand={async () => ({ status: "accepted" })}
        partialRate={12}
        onPartialRate={() => {}}
        onOpenLibrary={() => {}}
      />
    </SettingsPanel>,
  );

describe("AsrSettingsPane", () => {
  it("節は表示・認識・話者と辞書・エンジンの順", () => {
    const html = render();
    const at = ["表示", "認識", "話者・辞書", "エンジン"].map((title) =>
      html.indexOf(`</svg>${title}</button>`),
    );
    expect(at.every((i) => i >= 0)).toBe(true);
    expect([...at].sort((a, b) => a - b)).toEqual(at);
    expect(html).toContain('role="dialog"');
    expect(html).toContain('aria-modal="true"');
  });

  it("ワークスペースではカードにして、ホットワードや共通既定まですべて出す", () => {
    const html = render(true);
    expect(html).not.toContain("aria-pressed");
    expect(html).toContain("ホットワード");
    expect(html).toContain("既定の認識モード");
    expect(html).not.toContain("共通既定（すべてのプロジェクト）");
    expect(html).toContain('aria-label="認識の設定の範囲"');
    expect(html).toContain("話者ライブラリ");
    expect(html).not.toMatch(/sectionHeader/);
    for (const title of ["音声入力", "保存とバックアップ", "キーボードショートカット", "設定とデータの管理"]) {
      expect(html).toContain(`aria-label="${title}"`);
    }
  });
});
