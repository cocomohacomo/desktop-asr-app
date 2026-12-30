import { t } from "../locales/index.ts";
import { SEEK_SECONDS } from "../app/steps.ts";
import type { Command, CommandResult, PlaybackView } from "@desktop-asr/contract";
import {
  ChevronDown,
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
import { useContext, type ReactNode } from "react";
import { commandShown, type EditorCommandId } from "../app/editorCommands.ts";
import { formatClock, formatShort } from "../app/format.ts";
import type { ShortcutAction } from "../app/keyboardShortcuts.ts";
import { hasLoopPoints, LOOP_LABEL } from "../app/playbackMode.ts";
import { ShortcutBindingsContext } from "../app/shortcutHints.tsx";
import { useUiPrefs } from "../app/uiPrefs.ts";
import { useStreamValue, type StreamStore } from "../app/useStreamVisuals.ts";
import { IconButton } from "./IconButton.tsx";
import { MenuItems, PopoverButton, type MenuItem } from "./PopoverButton.tsx";
import styles from "./PlayerBar.module.css";

const RATES = Array.from({ length: 46 }, (_, index) => Number((0.5 + index * 0.1).toFixed(1)));

function withKey(label: string, key: string | undefined) {
  return key ? t("playerBar.withKey", { label, key }) : label;
}

/** 再生の位置と全体の長さ（毎フレーム変わるのはここだけ）。 */
function PlaybackTime({ store, total, rate }: { store: StreamStore; total: number; rate: number }) {
  const now = useStreamValue(store, (v) => formatShort(v.playbackPosition, rate));
  return (
    <span className={styles.time} title={t("playerBar.playbackTimeTitle")}>
      {now}
      <span className={styles.total}> / {formatShort(total, rate)}</span>
    </span>
  );
}

export interface PlayerBarProps {
  store: StreamStore;
  /** 録音中（一時停止中も含む）。 */
  recording: boolean;
  playback: PlaybackView | null;
  /** 音声の長さと標本化周波数。音声が無ければ null。 */
  audio: { totalSamples: number; sampleRate: number } | null;
  run: (command: Command) => Promise<CommandResult>;
  /** キーと同じ操作を行う。 */
  onAction: (action: ShortcutAction) => void;
  onSetPoint: (point: "a" | "b") => void;
  /** 録音・文字起こしの操作（要るときだけ。無ければ null）。 */
  activity?: ReactNode;
}

/**
 * 再生バー（APP-01 v5.2）。本文の下の真ん中に浮かせる: 戻る・再生・進む・時刻 │ くり返し・速度・音量 │
 * 録音・文字起こしの操作（録音中・認識中・文字起こしの前だけ）。使うものが無ければ出さない。
 */
export function PlayerBar(props: PlayerBarProps) {
  const { recording, playback, audio, run, onAction, onSetPoint, activity = null } = props;
  const bindings = useContext(ShortcutBindingsContext);
  const { buttonSize, commands } = useUiPrefs();
  const shows = (id: EditorCommandId) => commandShown(commands, id);
  const key = (action: ShortcutAction) => bindings[action][0];
  const rateHz = audio?.sampleRate ?? 16_000;
  const disabled = audio === null;

  const mode = playback?.mode ?? "stop";
  const playing = mode === "playing";
  const loop = playback?.loopMode ?? "off";
  const pointsReady = hasLoopPoints(playback);
  const speed = playback?.rate ?? 1;
  const speeds = RATES.includes(speed) ? RATES : [...RATES, speed].sort((x, y) => x - y);
  const volume = Math.round((playback?.volume ?? 1) * 100);
  const a = playback?.loopA ?? null;
  const b = playback?.loopB ?? null;
  const loopItem = (
    m: PlaybackView["loopMode"],
    action: ShortcutAction,
    label: string,
    note: string,
  ): MenuItem => ({
    key: m,
    label,
    note,
    checked: loop === m,
    hint: key(action),
    disabled: m === "range" && !pointsReady,
    onSelect: () => void run({ type: "SetLoop", mode: m }),
  });
  const pointItem = (point: "a" | "b", at: number | null): MenuItem => ({
    key: `point-${point}`,
    label: point === "a" ? t("playerBar.setA") : t("playerBar.setB"),
    note: at === null ? t("playerBar.pointUnset") : t("playerBar.pointNow", { at: formatClock(at, rateHz) }),
    hint: key(point === "a" ? "setLoopA" : "setLoopB"),
    stay: true,
    onSelect: () => onSetPoint(point),
  });

  if (!audio && !activity) return null;
  return (
    <div
      className={styles.bar}
      role="toolbar"
      aria-label={t("playerBar.bar")}
      data-command-labels={buttonSize === "small" ? "none" : "row"}
      data-player=""
    >
      {audio && <div className={styles.center} role="group" aria-label={t("playerBar.play")} data-command-labels="none">
        {shows("seekBack") && (
          <IconButton
            icon={RotateCcw}
            label={withKey(t("keyboardShortcuts.seekBackLabel", { seconds: SEEK_SECONDS }), key("seekBack"))}
            tip={t("playerBar.back3Tip")}
            disabled={disabled}
            onClick={() => onAction("seekBack")}
          />
        )}
        {shows("togglePlayback") && (
          <IconButton
            icon={playing ? Pause : Play}
            className={styles.play}
            aria-pressed={playing}
            label={withKey(playing ? t("playerBar.pause") : mode === "paused" ? t("playerBar.resume") : t("playerBar.play"), key("togglePlayback"))}
            tip={
              playing
                ? t("playerBar.pauseTip")
                : t("playerBar.playTip")
            }
            disabled={disabled}
            onClick={() => onAction("togglePlayback")}
          />
        )}
        {shows("seekForward") && (
          <IconButton
            icon={RotateCw}
            label={withKey(t("keyboardShortcuts.seekForwardLabel", { seconds: SEEK_SECONDS }), key("seekForward"))}
            tip={t("playerBar.forward3Tip")}
            disabled={disabled}
            onClick={() => onAction("seekForward")}
          />
        )}
        {shows("stopPlayback") && (
          <IconButton
            icon={Square}
            label={withKey(t("playerBar.stop"), key("stopPlayback"))}
            tip={t("playerBar.stopTip")}
            disabled={disabled || mode === "stop"}
            onClick={() => void run({ type: "SetPlaybackMode", mode: "stop" })}
          />
        )}
        {audio && !recording && (
          <PlaybackTime store={props.store} total={audio.totalSamples} rate={rateHz} />
        )}
      </div>}

      {audio && <div className={styles.right}>
        {shows("loop") && (
          <span className={styles.split} role="group" aria-label={t("playerBar.repeat")}>
          <IconButton
            icon={loop === "segment" ? Repeat1 : Repeat}
            text={{ off: t("playerBar.repeat"), segment: t("playerBar.textSegment"), range: "A-B" }[loop]}
            pressed={loop !== "off"}
            label={withKey(t("playerBar.repeatState", { loopLabel: LOOP_LABEL[loop] }), key("cyclePlaybackMode"))}
            tip={
              loop !== "off"
                ? t("playerBar.repeatOffTip")
                : pointsReady
                  ? t("playerBar.repeatRangeTip")
                  : t("playerBar.repeatSegmentTip")
            }
            disabled={disabled}
            onClick={() => onAction("cyclePlaybackMode")}
          />
          <PopoverButton
            side="above"
            icon={ChevronDown}
            size={12}
            className={styles.more}
            label={t("playerBar.chooseRepeat")}
            disabled={disabled}
          >
            {(close) => (
              <MenuItems
                close={close}
                items={[
                  loopItem("off", "loopOff", t("playerBar.repeatOff"), t("playerBar.repeatOffNote")),
                  loopItem("segment", "loopSegment", t("playerBar.repeatSegment"), t("playerBar.repeatSegmentNote")),
                  loopItem(
                    "range",
                    "loopRange",
                    t("playerBar.repeatRange"),
                    pointsReady ? t("playerBar.repeatRangeNote") : t("playerBar.repeatRangeSetup"),
                  ),
                  { ...pointItem("a", a), divided: true },
                  pointItem("b", b),
                  {
                    key: "clear",
                    label: t("playerBar.clearLabel"),
                    hint: key("clearLoopPoints"),
                    disabled: a === null && b === null,
                    onSelect: () => void run({ type: "SetLoopPoints", a: null, b: null }),
                  },
                ]}
              />
            )}
          </PopoverButton>
          </span>
        )}
        {shows("rate") && (
          <PopoverButton
            side="above"
            icon={Gauge}
            text={t("playerBar.speedShort", { speed: speed.toFixed(1) })}
            pressed={speed !== 1}
            label={t("playerBar.speedState", { speed: speed.toFixed(1) })}
            tip={t("playerBar.speedTip")}
            disabled={disabled}
          >
            {(close) => (
              <MenuItems
                close={close}
                items={speeds.map((r) => ({
                  key: String(r),
                  label: t("playerBar.speedOption", { rate: r.toFixed(1), note: r === 1 ? t("playerBar.normalSuffix") : "" }),
                  checked: r === speed,
                  onSelect: () => void run({ type: "SetRate", rate: r }),
                }))}
              />
            )}
          </PopoverButton>
        )}
        {shows("volume") && (
          <PopoverButton
            side="above"
            icon={volume === 0 ? VolumeX : Volume2}
            pressed={volume === 0}
            label={volume === 0 ? t("playerBar.muted") : t("playerBar.volumeState", { volume })}
            tip={t("playerBar.volumeTip")}
            disabled={disabled}
          >
            {() => (
              <label className={styles.volume}>
                <span>{t("playerBar.volume")}</span>
                <input
                  type="range"
                  min={0}
                  max={100}
                  step={5}
                  value={volume}
                  aria-label={t("playerBar.volumePercent")}
                  onChange={(e) => void run({ type: "SetVolume", volume: Number(e.target.value) / 100 })}
                />
                <output>{volume}%</output>
              </label>
            )}
          </PopoverButton>
        )}
      </div>}
      {activity && <div className={styles.activity}>{activity}</div>}
    </div>
  );
}
