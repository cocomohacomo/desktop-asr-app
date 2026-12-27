import type { Command, CommandResult, PlaybackView } from "@desktop-asr/contract";
import {
  Gauge,
  Pause,
  Play,
  Repeat,
  Repeat1,
  RotateCcw,
  RotateCw,
  Square,
  Volume2,
  VolumeX,
  X,
} from "lucide-react";
import { hasLoopPoints, LOOP_LABEL } from "../app/playbackMode.ts";
import { formatClock } from "../app/format.ts";
import { IconButton } from "./IconButton.tsx";
import styles from "./PlaybackControls.module.css";

const RATES = Array.from({ length: 46 }, (_, index) => Number((0.5 + index * 0.1).toFixed(1)));
const VOLUMES = Array.from({ length: 21 }, (_, index) => index * 5);

export interface PlaybackControlsProps {
  playback: PlaybackView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
  /** 再生 / 一時停止（再開は少し戻す, 親が持つ）。 */
  onTogglePlay: () => void;
  /** 秒だけ戻る・進む。 */
  onSeekBy: (seconds: number) => void;
  /** A・B を今の位置（止まっていればキャレットの発話の端）に置く。 */
  onSetPoint: (point: "a" | "b") => void;
  /** 音声の標本化周波数（A・B の時刻の表示）。 */
  sampleRate: number;
  /** ショートカットの表示（例: 再生 → "Alt+P"）。 */
  keys?: Partial<
    Record<
      "play" | "loop" | "back" | "forward" | "a" | "b" | "stop" | "clear" | "off" | "segment" | "range",
      string
    >
  >;
  disabled?: boolean;
}

const LOOP_ICON = { off: Repeat, segment: Repeat1, range: Repeat };

export function withKey(label: string, key: string | undefined) {
  return key ? `${label}（${key}）` : label;
}

/**
 * 本文の見出しの右の再生操作: 戻る・再生/一時停止・進む・停止 | ループ（なし/発話/A-B）と A・B | 速度・音量。
 * 再生・一時停止とループのしかたは別の軸（ループを変えても再生は止まらない）。
 */
export function PlaybackControls({
  playback,
  onCommand,
  onTogglePlay,
  onSeekBy,
  onSetPoint,
  sampleRate,
  keys = {},
  disabled = false,
}: PlaybackControlsProps) {
  const mode = playback?.mode ?? "stop";
  const loop = playback?.loopMode ?? "off";
  const playing = mode === "playing";
  const pointsReady = hasLoopPoints(playback);
  const rate = playback?.rate ?? 1;
  const volume = playback?.volume ?? 1;
  const a = playback?.loopA ?? null;
  const b = playback?.loopB ?? null;
  const setLoop = (next: PlaybackView["loopMode"]) =>
    void onCommand({ type: "SetLoop", mode: next });
  return (
    <span className={styles.bar} role="group" aria-label="再生">
      <span className={styles.group}>
        <IconButton
          icon={RotateCcw}
          text="戻る"
          label={withKey("3 秒戻る", keys.back)}
          disabled={disabled}
          onClick={() => onSeekBy(-3)}
        />
        <IconButton
          icon={playing ? Pause : Play}
          text={playing ? "一時停止" : "再生"} main
          pressed={playing}
          label={withKey(playing ? "一時停止" : mode === "paused" ? "再開" : "再生", keys.play)}
          disabled={disabled}
          className={styles.play}
          onClick={onTogglePlay}
        />
        <IconButton
          icon={RotateCw}
          text="進む"
          label={withKey("3 秒進む", keys.forward)}
          disabled={disabled}
          onClick={() => onSeekBy(3)}
        />
        <IconButton
          icon={Square}
          text="停止"
          label={withKey("停止（位置を戻す）", keys.stop)}
          disabled={disabled || mode === "stop"}
          onClick={() => void onCommand({ type: "SetPlaybackMode", mode: "stop" })}
        />
      </span>

      <span
        className={styles.segmented}
        role="radiogroup"
        aria-label={withKey("ループ", keys.loop)}
      >
        {(["off", "segment", "range"] as const).map((m) => {
          const Icon = LOOP_ICON[m];
          const unavailable = m === "range" && !pointsReady;
          return (
            <button
              key={m}
              type="button"
              role="radio"
              aria-checked={loop === m}
              className={[styles.segment, loop === m ? styles.segmentOn : ""].join(" ")}
              disabled={disabled || unavailable}
              title={unavailable ? "A と B を置くと選べます" : withKey(LOOP_LABEL[m], keys[m])}
              onClick={() => setLoop(m)}
            >
              {m !== "off" && <Icon size={13} aria-hidden="true" />}
              {m === "off" ? "なし" : m === "segment" ? "発話" : "A-B"}
            </button>
          );
        })}
      </span>

      <span className={styles.group}>
        <button
          type="button"
          className={[styles.point, a !== null ? styles.pointSet : ""].join(" ")}
          disabled={disabled}
          title={withKey("A を今の位置に置く", keys.a)}
          onClick={() => onSetPoint("a")}
        >
          A{a !== null && <span className={styles.pointTime}>{formatClock(a, sampleRate)}</span>}
        </button>
        <button
          type="button"
          className={[styles.point, b !== null ? styles.pointSet : ""].join(" ")}
          disabled={disabled}
          title={withKey("B を今の位置に置く", keys.b)}
          onClick={() => onSetPoint("b")}
        >
          B{b !== null && <span className={styles.pointTime}>{formatClock(b, sampleRate)}</span>}
        </button>
        {(a !== null || b !== null) && (
          <IconButton
            icon={X}
            label={withKey("A・B を消す", keys.clear)}
            disabled={disabled}
            onClick={() => void onCommand({ type: "SetLoopPoints", a: null, b: null })}
          />
        )}
      </span>

      <label className={styles.field} title="再生速度">
        <Gauge size={14} aria-hidden="true" />
        <select
          className={styles.select}
          aria-label="再生速度"
          value={RATES.includes(rate) ? rate : ""}
          onChange={(e) => void onCommand({ type: "SetRate", rate: Number(e.target.value) })}
        >
          {!RATES.includes(rate) && <option value="">{rate.toFixed(1)}×</option>}
          {RATES.map((r) => (
            <option key={r} value={r}>
              {Number.isInteger(r) ? r.toFixed(1) : r}×
            </option>
          ))}
        </select>
      </label>
      <label className={styles.field} title="音量">
        {volume === 0 ? <VolumeX size={14} aria-hidden="true" /> : <Volume2 size={14} aria-hidden="true" />}
        <select
          className={styles.select}
          aria-label="音量"
          value={Math.round(volume * 100)}
          onChange={(e) => void onCommand({ type: "SetVolume", volume: Number(e.target.value) / 100 })}
        >
          {VOLUMES.includes(Math.round(volume * 100)) ? null : (
            <option value={Math.round(volume * 100)}>{Math.round(volume * 100)}%</option>
          )}
          {VOLUMES.map((v) => (
            <option key={v} value={v}>
              {v}%
            </option>
          ))}
        </select>
      </label>
    </span>
  );
}
