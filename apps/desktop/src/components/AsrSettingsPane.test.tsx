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

const render = (page = false, detail = true, settings = defaultAsrSettings(defaultDictionaries())) =>
  renderToStaticMarkup(
    <SettingsPanel onClose={() => {}}>
      <AsrSettingsPane
        page={page}
        initialDetail={detail}
        settings={settings}
        features={defaultFeatures()}
        onCommand={async () => ({ status: "accepted" })}
        partialRate={12}
        onPartialRate={() => {}}
        onOpenLibrary={() => {}}
      />
    </SettingsPanel>,
  );

describe("AsrSettingsPane", () => {
  it("節は表示・認識・話者と辞書・エンジンの状態の順", () => {
    const html = render();
    const at = ["表示", "認識", "話者・辞書", "認識エンジンの状態"].map((title) =>
      html.indexOf(`</svg>${title}</button>`),
    );
    expect(at.every((i) => i >= 0)).toBe(true);
    expect([...at].sort((a, b) => a - b)).toEqual(at);
    expect(html).toContain('role="dialog"');
    expect(html).toContain('aria-modal="true"');
  });

  it("ワークスペースでは左に分類、右に 1 列の行で、すべて表示が既定", () => {
    const html = render(true);
    expect(html).toContain('aria-label="設定の分類"');
    expect(html).toContain('aria-current="page"');
    expect(html).not.toContain("aria-pressed");
    expect(html).toContain("ホットワード");
    expect(html).toContain("既定の認識モード");
    expect(html).toContain("話者ライブラリ");
    expect(html).not.toMatch(/sectionHeader/);
    for (const title of ["録音の入力", "保存とバックアップ", "キーボードショートカット", "設定とデータの管理"]) {
      expect(html).toContain(`aria-label="${title}"`);
    }
  });

  it("認識経過表示は「表示」に 1 つだけあり、既定はオフ", () => {
    const html = render(true);
    const toggles = html.match(/<button[^>]*aria-label="認識経過表示"[^>]*>/g) ?? [];
    expect(toggles).toHaveLength(1);
    expect(toggles[0]).toContain('aria-checked="false"');
  });

  it("範囲は大分類（編集中のプロジェクトのみ・全プロジェクト共通）にまとめ、項目のバッジは出さない", () => {
    const html = render(true);
    for (const label of ["編集中のプロジェクトのみ", "全プロジェクト共通"]) {
      expect(html).toContain(`>${label}</h2>`);
    }
    expect(html).not.toMatch(/_badge-(pc|app|project)_/);
    // テーマとフォントは「表示」の中のまとまり
    expect(html).toContain('aria-label="テーマとフォント"');
    expect(html).not.toContain('aria-label="テーマとフォント"><h2');
    expect(html).toContain('aria-label="認識"');
    expect(html).toContain('aria-label="全プロジェクト共通の既定"');
    // 英語モデル・話者識別・正文化の既定は、エンジンの節でなく各節の「既定」に一度だけ置く
    expect(html.match(/aria-label="全プロジェクト共通の既定: 英語モデル"/g)).toHaveLength(1);
    expect(html.match(/aria-label="全プロジェクト共通の既定: 話者識別"/g)).toHaveLength(1);
    expect(html).toContain('role="switch"');
  });

  it("初めは基本設定だけを出し、詳細設定への切り替えを置く", () => {
    for (const page of [true, false]) {
      const html = render(page, false);
      expect(html).toMatch(/aria-checked="true"[^>]*>基本設定</);
      expect(html).toMatch(/aria-checked="false"[^>]*>詳細設定</);
      for (const label of ["明るさ", "ボタンの大きさ", "主言語", "ホットワード", "話者識別の既定"]) {
        expect(html).toContain(label);
      }
      for (const label of ["既定の認識モード", "画面のフォント", "キーボードショートカット", "設定とデータの管理", "この文書の認識と話者"]) {
        expect(html).not.toContain(label);
      }
    }
  });

  it("この文書だけの値を変えてあれば、基本設定にもその項目を出す", () => {
    const settings = { ...defaultAsrSettings(defaultDictionaries()), projectSpeakers: false, effectiveSpeakers: false };
    const html = render(true, false, settings);
    expect(html).toContain('aria-label="この文書の認識と話者"');
    expect(html).toContain('aria-label="話者識別"');
    expect(html).not.toContain('aria-label="正文化（ケバ取り・整文）"');
  });
});
