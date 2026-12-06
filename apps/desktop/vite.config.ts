import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// Tauri の開発サーバーは固定ポートを前提にする（src-tauri/tauri.conf.json の devUrl）。
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 5173, strictPort: true },
  envPrefix: ["VITE_", "TAURI_ENV_"],
  build: { target: "es2022", sourcemap: true },
});
