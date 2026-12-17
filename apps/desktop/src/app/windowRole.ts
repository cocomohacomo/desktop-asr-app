// このウェブビューが主のウィンドウか、録音のミニウィンドウか。
import { isTauri, tauriWindowLabel } from "../backend/tauriBackend.ts";

export type WindowRole = "main" | "recorder";

/** Tauri ではウィンドウの名前、ブラウザ（プレビュー）では `?view=recorder` で決める。 */
export function currentWindowRole(): WindowRole {
  if (typeof window === "undefined") return "main";
  if (isTauri()) return tauriWindowLabel() === "recorder" ? "recorder" : "main";
  return new URLSearchParams(window.location.search).get("view") === "recorder"
    ? "recorder"
    : "main";
}
