import type { Command, CommandResult, InputDevicesView, PlaybackView, StatusView } from "@desktop-asr/contract";
import {
  Gauge,
  Mic,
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
import { useContext } from "react";
import { commandShown, type EditorCommandId } from "../app/editorCommands.ts";
import { formatClock, formatShort } from "../app/format.ts";
import { keysLabel, type ShortcutAction } from "../app/keyboardShortcuts.ts";
import { hasLoopPoints, LOOP_LABEL } from "../app/playbackMode.ts";
import { ShortcutBindingsContext } from "../app/shortcutHints.tsx";
import { useUiPrefs } from "../app/uiPrefs.ts";
import { useStreamValue, type StreamStore } from "../app/useStreamVisuals.ts";
import { IconButton } from "./IconButton.tsx";
import { MenuItems, PopoverButton, type MenuItem } from "./PopoverButton.tsx";
import { RecognitionButton } from "./RecognitionButton.tsx";
import { activeSource } from "./RecordingSourcePicker.tsx";
import styles from "./PlayerBar.module.css";

const RATES = Array.from({ length: 46 }, (_, index) => Number((0.5 + index * 0.1).toFixed(1)));

function withKey(label: string, key: string | undefined) {
  return key ? `${label}（${key}）` : label;
}

/** 再生の位置と全体の長さ（毎フレーム変わるのはここだけ）。 */
function PlaybackTime({ store, total, rate }: { store: StreamStore; total: number; rate: number }) {
  const now = useStreamValue(store, (v) => formatShort(v.playbackPosition, rate));
  return (
    <span className={styles.time} title="再生の位置 / 音声の長さ">
      {now}
      <span className={styles.total}> / {formatShort(total, rate)}</span>
    </span>
  );
}

function RecordedTime({ store, rate }: { store: StreamStore; rate: number }) {
  return <>{useStreamValue(store, (v) => formatShort(v.capturedUntil, rate))}</>;
}

export interface PlayerBarProps {
  store: StreamStore;
  /** 録音中（一時停止中も含む）。 */
  recording: boolean;
  paused: boolean;
  /** マイクを開き直していて、まだ再開できない。 */
  waitingDevice: boolean;
  hasContent: boolean;
  readOnly: boolean;
  saving: boolean;
  asrRunning: boolean;
  recognitionDisabledReason: string | undefined;
  inputDevices: InputDevicesView | null;
  asr: StatusView["asr"] | undefined;
  playback: PlaybackView | null;
  /** 音声の長さと標本化周波数。音声が無ければ null。 */
  audio: { totalSamples: number; sampleRate: number } | null;
  run: (command: Command) => Promise<CommandResult>;
  /** キーと同じ操作を行う。 */
  onAction: (action: ShortcutAction) => void;
  onSetPoint: (point: "a" | "b") => void;
}

/**
 * 編集画面の下のバー（APP-01 v5.0）: 録音・文字起こし │ 戻る・再生・進む・時刻 │ くり返し・速度・音量。
 * 録音中は、出すボタンの選択や窓の幅によらず、録音時間・休止・停止をいつも出す。
 */
export function PlayerBar(props: PlayerBarProps) {
  const { recording, paused, playback, audio, run, onAction, onSetPoint } = props;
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
    label: point === "a" ? "A（始まり）を今の位置にする" : "B（終わり）を今の位置にする",
    note: at === null ? "まだ決めていません" : `今は ${formatClock(at, rateHz)}`,
    hint: key(point === "a" ? "setLoopA" : "setLoopB"),
    stay: true,
    onSelect: () => onSetPoint(point),
  });

  return (
    <div
      className={styles.bar}
      role="toolbar"
      aria-label="録音と再生"
      data-command-labels={buttonSize === "small" ? "none" : "row"}
      data-player=""
    >
      <div className={styles.left}>
        {recording ? (
          <div className={styles.recording} role="group" aria-label="録音">
            <span className={styles.recordingState} data-paused={paused || undefined}>
              <span className={styles.dot} aria-hidden="true" />
              <span>{paused ? "休止中" : "録音中"}</span>
              <span className={styles.recorded}>
                <RecordedTime store={props.store} rate={rateHz} />
              </span>
            </span>
            <IconButton
              icon={paused ? Play : Pause}
              text={paused ? "再開" : "休止"}
              label={withKey(paused ? "録音を再開する" : "録音を一時停止する", key("pauseRecording"))}
              tip={
                paused
                  ? "同じ文書に、続きから録音します。"
                  : "録音を休みます。再開すると、同じ文書に続けて録れます。"
              }
              tone="recording"
              disabled={paused && props.waitingDevice}
              onClick={() => onAction("pauseRecording")}
            />
            <IconButton
              icon={Square}
              text="停止"
              className={styles.stop}
              label={withKey("録音を止める", key("toggleRecording"))}
              tip="録音を終えるかを確かめます。次の録音は新しい文書になるので、続けて録るときは「休止」を使います。"
              tone="recording"
              onClick={() => onAction("toggleRecording")}
            />
          </div>
        ) : (
          shows("toggleRecording") && (
            <IconButton
              icon={Mic}
              text="録音"
              className={styles.record}
              label={withKey("録音を始める", key("toggleRecording"))}
              tip={`${
                {
                  meeting: "マイクと PC の音（Web会議の相手の声）の両方",
                  mic: "マイクの音",
                  loopback: "PC で鳴っている音",
                }[activeSource(props.inputDevices).kind]
              }を録りながら、話した内容を文字にします。${
                props.hasContent ? "今の文書とは別の、新しい文書に録ります。" : ""
              }`}
              tone="recording"
              disabled={props.readOnly || props.asrRunning || props.saving}
              onClick={() => onAction("toggleRecording")}
            />
          )
        )}
        {/* 動いている間は、隠していても止められるように出す。 */}
        {((shows("startRecognition") && !recording) || props.asr?.jobId) && (
          <RecognitionButton
            asr={props.asr}
            disabledReason={props.recognitionDisabledReason}
            startKeys={keysLabel(bindings, "startRecognition")}
            stopKey={key("stopRecognition")}
            onCommand={run}
          />
        )}
      </div>

      <div className={styles.center} role="group" aria-label="再生" data-command-labels="none">
        {shows("seekBack") && (
          <IconButton
            icon={RotateCcw}
            label={withKey("3 秒戻る", key("seekBack"))}
            tip="聞き逃したときに、少し前から聞き直します。"
            disabled={disabled}
            onClick={() => onAction("seekBack")}
          />
        )}
        {shows("togglePlayback") && (
          <IconButton
            icon={playing ? Pause : Play}
            className={styles.play}
            aria-pressed={playing}
            label={withKey(playing ? "一時停止" : mode === "paused" ? "再開" : "再生", key("togglePlayback"))}
            tip={
              playing
                ? "今の位置で止めます。もう一度押すと続きを聞けます。"
                : "音声を聞きます。鳴っている所の文字に色が付きます。"
            }
            disabled={disabled}
            onClick={() => onAction("togglePlayback")}
          />
        )}
        {shows("seekForward") && (
          <IconButton
            icon={RotateCw}
            label={withKey("3 秒進む", key("seekForward"))}
            tip="少し先へ飛ばします。"
            disabled={disabled}
            onClick={() => onAction("seekForward")}
          />
        )}
        {shows("stopPlayback") && (
          <IconButton
            icon={Square}
            label={withKey("停止", key("stopPlayback"))}
            tip="再生をやめます。次の再生は、カーソルのある発話の始めからになります。"
            disabled={disabled || mode === "stop"}
            onClick={() => void run({ type: "SetPlaybackMode", mode: "stop" })}
          />
        )}
        {audio && !recording && (
          <PlaybackTime store={props.store} total={audio.totalSamples} rate={rateHz} />
        )}
      </div>

      <div className={styles.right}>
        {shows("loop") && (
          <PopoverButton
            side="above"
            icon={loop === "segment" ? Repeat1 : Repeat}
            text={{ off: "くり返し", segment: "発話", range: "A-B" }[loop]}
            pressed={loop !== "off"}
            label={withKey(`くり返し: ${LOOP_LABEL[loop]}`, key("cyclePlaybackMode"))}
            tip="同じ所をくり返し聞くかどうかと、その範囲を選びます。"
            disabled={disabled}
          >
            {(close) => (
              <MenuItems
                close={close}
                items={[
                  loopItem("off", "loopOff", "くり返さない", "最後まで続けて再生します"),
                  loopItem("segment", "loopSegment", "発話をくり返す", "カーソルのある発話を、何度も再生します"),
                  loopItem(
                    "range",
                    "loopRange",
                    "A から B をくり返す",
                    pointsReady ? "決めた範囲を、何度も再生します" : "先に下で A と B の位置を決めます",
                  ),
                  { ...pointItem("a", a), divided: true },
                  pointItem("b", b),
                  {
                    key: "clear",
                    label: "A と B を消す",
                    hint: key("clearLoopPoints"),
                    disabled: a === null && b === null,
                    onSelect: () => void run({ type: "SetLoopPoints", a: null, b: null }),
                  },
                ]}
              />
            )}
          </PopoverButton>
        )}
        {shows("rate") && (
          <PopoverButton
            side="above"
            icon={Gauge}
            text={`${speed.toFixed(1)}倍`}
            pressed={speed !== 1}
            label={`再生の速さ: ${speed.toFixed(1)} 倍`}
            tip="ゆっくり聞き取ったり、速く聞き流したりできます。声の高さは変わりません。"
            disabled={disabled}
          >
            {(close) => (
              <MenuItems
                close={close}
                items={speeds.map((r) => ({
                  key: String(r),
                  label: `${r.toFixed(1)} 倍${r === 1 ? "（ふつう）" : ""}`,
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
                  onChange={(e) => void run({ type: "SetVolume", volume: Number(e.target.value) / 100 })}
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
