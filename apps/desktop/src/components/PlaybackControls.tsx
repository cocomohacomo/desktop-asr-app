import type {
  Command,
  CommandResult,
  PlaybackView,
} from "@desktop-asr/contract";
import { Repeat, Repeat1, Square } from "lucide-react";
import {
  nextPlaybackMode,
  PLAYBACK_MODE_LABEL,
  playbackUiMode,
  SUPPORTED_PLAYBACK_MODES,
} from "../app/playbackMode.ts";
import { Button } from "./Button.tsx";
import styles from "./PlaybackControls.module.css";

const RATES = Array.from({ length: 46 }, (_, index) =>
  Number((0.5 + index * 0.1).toFixed(1)),
);
const VOLUMES = Array.from({ length: 21 }, (_, index) => index * 5);

export interface PlaybackControlsProps {
  playback: PlaybackView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
}

const MODE_ICON = { segmentLoop: Repeat1, chunkLoop: Repeat, stop: Square };

/**
 * ヘッダーの再生操作（v3.0）: モード切替式の再生ボタン・速度・音量。
 * ボタンはいまのモードを示し、押すと次のモードへ（セグメントループ → チャンクループ → 停止）。
 */
export function PlaybackControls({
  playback,
  onCommand,
}: PlaybackControlsProps) {
  const mode = playbackUiMode(playback?.mode);
  const next = nextPlaybackMode(mode);
  const Icon = MODE_ICON[mode];
  const chunkNote = SUPPORTED_PLAYBACK_MODES.has("chunkLoop")
    ? ""
    : "（チャンクループは準備中）";
  const rate = playback?.rate ?? 1;
  const volume = playback?.volume ?? 1;
  return (
    <>
      <Button
        variant={mode === "stop" ? "default" : "primary"}
        className={styles.mode}
        aria-label={`再生モード: ${PLAYBACK_MODE_LABEL[mode]}`}
        title={`押すと「${PLAYBACK_MODE_LABEL[next]}」に切り替え${chunkNote}`}
        onClick={() =>
          void onCommand({
            type: "SetPlaybackMode",
            // 契約にあるモードだけを送る（next は使えるモードに限る）。
            mode: next === "segmentLoop" ? "segmentLoop" : "stop",
          })
        }
      >
        <Icon size={14} aria-hidden="true" />
        <span className={styles.modeLabel}>{PLAYBACK_MODE_LABEL[mode]}</span>
      </Button>
      <select
        className={styles.select}
        aria-label="再生速度"
        value={RATES.includes(rate) ? rate : ""}
        onChange={(e) =>
          void onCommand({ type: "SetRate", rate: Number(e.target.value) })
        }
      >
        {!RATES.includes(rate) && <option value="">{rate.toFixed(1)}×</option>}
        {RATES.map((r) => (
          <option key={r} value={r}>
            {Number.isInteger(r) ? r.toFixed(1) : r}×
          </option>
        ))}
      </select>
      <select
        className={styles.select}
        aria-label="音量"
        value={Math.round(volume * 100)}
        onChange={(e) =>
          void onCommand({
            type: "SetVolume",
            volume: Number(e.target.value) / 100,
          })
        }
      >
        {VOLUMES.includes(Math.round(volume * 100)) ? null : (
          <option value={Math.round(volume * 100)}>
            音量 {Math.round(volume * 100)}%
          </option>
        )}
        {VOLUMES.map((v) => (
          <option key={v} value={v}>
            音量 {v}%
          </option>
        ))}
      </select>
    </>
  );
}
