import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// Tauri の開発サーバーは固定ポートを前提にする（src-tauri/tauri.conf.json の devUrl）。
// `--mode preview` はプレビューのページ用（相対パス・ソースマップなし・dist-preview へ）。
export default defineConfig(({ mode }) => ({
  plugins: [
    react(),
    {
      name: "preview-page-meta",
      transformIndexHtml: (html) =>
        mode === "preview"
          ? html.replace(
              "<title>Desktop ASR</title>",
              "<title>Desktop ASR UI プレビュー</title>\n" +
                '    <meta name="claude:search" content="デスクトップの文字起こしアプリの画面を、試験用のデータでブラウザから操作できるプレビュー。ホーム、取り込み、文字起こしの編集画面、波形、話者・辞書のライブラリ、設定を触れる。左下の切り替えで編集中・録音中・保存失敗などの状態を選ぶ。" />',
            )
          : html,
    },
  ],
  base: mode === "preview" ? "./" : "/",
  clearScreen: false,
  server: { port: 5173, strictPort: true },
  envPrefix: ["VITE_", "TAURI_ENV_"],
  build:
    mode === "preview"
      ? { target: "es2022", sourcemap: false, outDir: "dist-preview" }
      : { target: "es2022", sourcemap: true },
}));
