import type { StatusView } from "@desktop-asr/contract";

/**
 * 起動の途中の段階。
 * - core: コア（設定・最近のプロジェクト・復旧の検査）の準備中。まだ何も届いていない。
 * - engine: 音声認識のモデルを読み込んでいる。録音・編集はできる。
 */
export type StartupPhase = "core" | "engine";

/** 状態から起動の段階を決める。済んでいる・音声認識を使えないときは null。 */
export function startupPhase(
  status: Pick<StatusView, "engines"> | null,
): StartupPhase | null {
  if (!status) return "core";
  return status.engines.live === "preparing" ? "engine" : null;
}
