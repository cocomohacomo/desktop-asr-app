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
} from "lucide-react";
import type { SidebarValue } from "../app/sidebarCommands.ts";
import { hasLoopPoints, LOOP_LABEL } from "../app/playbackMode.ts";
import { formatClock } from "../app/format.ts";
import { IconButton } from "./IconButton.tsx";
import { MenuItems, PopoverButton, type MenuItem } from "./PopoverButton.tsx";
import styles from "./PlaybackControls.module.css";

const RATES = Array.from({ length: 46 }, (_, index) => Number((0.5 + index * 0.1).toFixed(1)));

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
  /** その操作を出すか。 */
  shows: (id: PlaybackCommandId) => boolean;
}

/** 再生の操作（左のサイドバーのコマンドの名前）。 */
export type PlaybackCommandId =
  | "seekBack"
  | "togglePlayback"
  | "seekForward"
  | "stopPlayback"
  | SidebarValue;

export function withKey(label: string, key: string | undefined) {
  return key ? `${label}（${key}）` : label;
}

const LOOP_TEXT = { off: "くり返し", segment: "発話", range: "A-B" };

/**
 * サイドバーの再生操作: 戻る・再生/一時停止・進む・停止 | くり返し（なし/発話/A-B と A・B の位置）| 速度 | 音量。
 * 再生・一時停止とくり返しのしかたは別の軸（くり返しを変えても再生は止まらない）。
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
  shows,
}: PlaybackControlsProps) {
  const mode = playback?.mode ?? "stop";
  const loop = playback?.loopMode ?? "off";
  const playing = mode === "playing";
  const pointsReady = hasLoopPoints(playback);
  const rate = playback?.rate ?? 1;
  const volume = Math.round((playback?.volume ?? 1) * 100);
  const a = playback?.loopA ?? null;
  const b = playback?.loopB ?? null;
  const setVolume = (percent: number) =>
    void onCommand({ type: "SetVolume", volume: percent / 100 });
  const rates = RATES.includes(rate) ? RATES : [...RATES, rate].sort((x, y) => x - y);
  const loopItem = (m: PlaybackView["loopMode"], label: string, note: string): MenuItem => ({
    key: m,
    label,
    note,
    checked: loop === m,
    hint: keys[m],
    disabled: m === "range" && !pointsReady,
    onSelect: () => void onCommand({ type: "SetLoop", mode: m }),
  });
  const pointItem = (point: "a" | "b", at: number | null): MenuItem => ({
    key: `point-${point}`,
    label: point === "a" ? "A（始まり）を今の位置にする" : "B（終わり）を今の位置にする",
    note: at === null ? "まだ決めていません" : `今は ${formatClock(at, sampleRate)}`,
    hint: keys[point],
    stay: true,
    onSelect: () => onSetPoint(point),
  });
  return (
    <div className={styles.controls} role="group" aria-label="再生">
      <div className={styles.row}>
        {shows("seekBack") && (
          <IconButton
            icon={RotateCcw}
            text="戻る"
            label={withKey("3 秒戻る", keys.back)}
            tip="聞き逃したときに、少し前から聞き直します。"
            disabled={disabled}
            onClick={() => onSeekBy(-3)}
          />
        )}
        {shows("togglePlayback") && (
          <IconButton
            icon={playing ? Pause : Play}
            text={playing ? "一時停止" : "再生"}
            pressed={playing}
            label={withKey(playing ? "一時停止" : mode === "paused" ? "再開" : "再生", keys.play)}
            tip={playing ? "今の位置で止めます。もう一度押すと続きを聞けます。" : "音声を聞きます。鳴っている所の文字に色が付きます。"}
            disabled={disabled}
            onClick={onTogglePlay}
          />
        )}
        {shows("seekForward") && (
          <IconButton
            icon={RotateCw}
            text="進む"
            label={withKey("3 秒進む", keys.forward)}
            tip="少し先へ飛ばします。"
            disabled={disabled}
            onClick={() => onSeekBy(3)}
          />
        )}
        {shows("stopPlayback") && (
          <IconButton
            icon={Square}
            text="停止"
            label={withKey("停止", keys.stop)}
            tip="再生をやめます。次の再生は、カーソルのある発話の始めからになります。"
            disabled={disabled || mode === "stop"}
            onClick={() => void onCommand({ type: "SetPlaybackMode", mode: "stop" })}
          />
        )}
      </div>
      <div className={styles.row}>
        {shows("loop") && (
          <PopoverButton
            side="right"
            icon={loop === "segment" ? Repeat1 : Repeat}
            text={LOOP_TEXT[loop]}
            pressed={loop !== "off"}
            label={withKey(`くり返し: ${LOOP_LABEL[loop]}`, keys.loop)}
            tip="同じ所をくり返し聞くかどうかと、その範囲を選びます。"
            disabled={disabled}
          >
            {(close) => (
              <MenuItems
                close={close}
                items={[
                  loopItem("off", "くり返さない", "最後まで続けて再生します"),
                  loopItem("segment", "発話をくり返す", "カーソルのある発話を、何度も再生します"),
                  loopItem(
                    "range",
                    "A から B をくり返す",
                    pointsReady ? "決めた範囲を、何度も再生します" : "先に下で A と B の位置を決めます",
                  ),
                  pointItem("a", a),
                  pointItem("b", b),
                  {
                    key: "clear",
                    label: "A と B を消す",
                    hint: keys.clear,
                    disabled: a === null && b === null,
                    onSelect: () => void onCommand({ type: "SetLoopPoints", a: null, b: null }),
                  },
                ]}
              />
            )}
          </PopoverButton>
        )}
        {shows("rate") && (
          <PopoverButton
            side="right"
            icon={Gauge}
            text={`速度${rate.toFixed(1)}`}
            pressed={rate !== 1}
            label={`再生の速さ: ${rate.toFixed(1)} 倍`}
            tip="ゆっくり聞き取ったり、速く聞き流したりできます。声の高さは変わりません。"
            disabled={disabled}
          >
            {(close) => (
              <MenuItems
                close={close}
                items={rates.map((r) => ({
                  key: String(r),
                  label: `${r.toFixed(1)} 倍${r === 1 ? "（ふつう）" : ""}`,
                  checked: r === rate,
                  onSelect: () => void onCommand({ type: "SetRate", rate: r }),
                }))}
              />
            )}
          </PopoverButton>
        )}
        {shows("volume") && (
          <PopoverButton
            side="right"
            icon={volume === 0 ? VolumeX : Volume2}
            text={`音量${volume}`}
            pressed={volume === 0}
            label={volume === 0 ? "音量: 消音中" : `音量: ${volume}%`}
            tip="このアプリで聞く音の大きさです。録音や書き出しの音は変わりません。"
            disabled={disabled}
          >
            {() => (
              <label className={styles.volume}>
                <span>音量</span>
                <input
                  type="range"
                  min={0}
                  max={100}
                  step={5}
                  value={volume}
                  aria-label="音量（%）"
                  onChange={(e) => setVolume(Number(e.target.value))}
                />
                <output>{volume}%</output>
              </label>
            )}
          </PopoverButton>
        )}
      </div>
    </div>
  );
}
