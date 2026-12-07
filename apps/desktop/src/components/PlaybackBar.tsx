import type { Command, PlaybackView } from "@desktop-asr/contract";
import { Button } from "./Button.tsx";
import styles from "./PlaybackBar.module.css";

export interface PlaybackBarProps {
  playback: PlaybackView | null;
  onCommand: (command: Command) => Promise<unknown>;
}

function formatRate(rate: number): string {
  return `${rate.toFixed(1)}×`;
}

/** APP-03: 再生コントロール（停止 / Segment ループ / 速度 / 音量）。 */
export function PlaybackBar({ playback, onCommand }: PlaybackBarProps) {
  const mode = playback?.mode ?? "stop";
  const rate = playback?.rate ?? 1;
  const volume = playback?.volume ?? 1;
  const playing = mode === "segmentLoop";

  return (
    <div className={styles.bar} aria-label="再生コントロール">
      <Button
        variant={playing ? "primary" : "default"}
        onClick={() =>
          void onCommand({
            type: "SetPlaybackMode",
            mode: playing ? "stop" : "segmentLoop",
          })
        }
      >
        {playing ? "停止" : "再生"}
      </Button>
      <label className={styles.field}>
        速度
        <input
          type="range"
          min={0.5}
          max={5}
          step={0.1}
          value={rate}
          aria-valuetext={formatRate(rate)}
          onChange={(e) =>
            void onCommand({
              type: "SetRate",
              rate: Number(e.target.value),
            })
          }
        />
        <span className={styles.value}>{formatRate(rate)}</span>
      </label>
      <label className={styles.field}>
        音量
        <input
          type="range"
          min={0}
          max={1}
          step={0.05}
          value={volume}
          onChange={(e) =>
            void onCommand({
              type: "SetVolume",
              volume: Number(e.target.value),
            })
          }
        />
        <span className={styles.value}>{Math.round(volume * 100)}%</span>
      </label>
    </div>
  );
}
