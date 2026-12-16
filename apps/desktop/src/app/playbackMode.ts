import type { PlaybackMode } from "@desktop-asr/contract";

/**
 * 再生ボタンのモード（v3.0）。クリックごとに
 * セグメントループ → チャンクループ → 停止 の順に切り替える。
 * チャンクループは契約に入るまで（計画 §8-1）選べない。
 */
export type PlaybackUiMode = "segmentLoop" | "chunkLoop" | "stop";

export const PLAYBACK_MODE_ORDER: readonly PlaybackUiMode[] = [
  "segmentLoop",
  "chunkLoop",
  "stop",
];

export const PLAYBACK_MODE_LABEL: Record<PlaybackUiMode, string> = {
  segmentLoop: "セグメントループ",
  chunkLoop: "チャンクループ",
  stop: "停止",
};

/** いまの契約で使えるモード。 */
export const SUPPORTED_PLAYBACK_MODES: ReadonlySet<PlaybackUiMode> = new Set([
  "segmentLoop",
  "stop",
] satisfies PlaybackMode[]);

/** 次のモード。使えないモードは飛ばす。 */
export function nextPlaybackMode(
  current: PlaybackUiMode,
  supported: ReadonlySet<PlaybackUiMode> = SUPPORTED_PLAYBACK_MODES,
): PlaybackUiMode {
  const start = PLAYBACK_MODE_ORDER.indexOf(current);
  for (let step = 1; step <= PLAYBACK_MODE_ORDER.length; step += 1) {
    const next =
      PLAYBACK_MODE_ORDER[(start + step) % PLAYBACK_MODE_ORDER.length]!;
    if (supported.has(next)) return next;
  }
  return current;
}

/** 契約の再生状態から、ボタンのモードを求める。 */
export function playbackUiMode(mode: string | undefined): PlaybackUiMode {
  return mode === "segmentLoop" || mode === "chunkLoop" ? mode : "stop";
}
