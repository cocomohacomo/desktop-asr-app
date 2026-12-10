import type {
  Command,
  CommandResult,
  PlaybackView,
} from "@desktop-asr/contract";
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

/** 文字起こしの見出しの再生操作（APP-03）: ループ再生・速度・音量。 */
export function PlaybackControls({
  playback,
  onCommand,
}: PlaybackControlsProps) {
  const playing = playback?.mode === "segmentLoop";
  const rate = playback?.rate ?? 1;
  const volume = playback?.volume ?? 1;
  return (
    <>
      <Button
        variant={playing ? "primary" : "default"}
        aria-pressed={playing}
        onClick={() =>
          void onCommand({
            type: "SetPlaybackMode",
            mode: playing ? "stop" : "segmentLoop",
          })
        }
      >
        ループ再生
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
