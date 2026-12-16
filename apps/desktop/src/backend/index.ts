// Backend の選択: Tauri 内では本番実装、ブラウザ（pnpm dev）では Mock。
// Mock のシナリオは URL の ?scenario=idle か #idle で選ぶ（# はプレビューのページ用）。
import type { Backend } from "./Backend.ts";
import { createMockBackend } from "./mock/MockBackend.ts";
import { SCENARIO_NAMES, type ScenarioName } from "./mock/scenarios.ts";
import { createTauriBackend, isTauri } from "./tauriBackend.ts";

export type { Backend, PathKind, Unsubscribe } from "./Backend.ts";

export function scenarioFromUrl(): ScenarioName {
  const name =
    new URLSearchParams(window.location.search).get("scenario") ??
    window.location.hash.slice(1);
  return SCENARIO_NAMES.find((n) => n === name) ?? "idle";
}

export function createBackend(): Backend {
  return isTauri()
    ? createTauriBackend()
    : createMockBackend(scenarioFromUrl());
}
