import type {
  Command,
  CommandResult,
  InputDevicesView,
} from "@desktop-asr/contract";
import { Mic, MonitorSpeaker, RefreshCw, SlidersHorizontal, Users } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Backend } from "../backend/index.ts";
import { hasSignal, signalState, type SignalState } from "../app/inputLevel.ts";
import { useStreamStore, useStreamValue } from "../app/useStreamVisuals.ts";
import { IconButton } from "./IconButton.tsx";
import { PopoverButton } from "./PopoverButton.tsx";
import styles from "./RecordingSourcePicker.module.css";
import { tr } from "../i18n.ts";

/** Web会議（マイクと PC の音の両方）、マイクだけ、PC の音だけ。 */
export type SourceKind = "meeting" | "mic" | "loopback";

const MIC_DEFAULT = "mic:default";
const MEETING = "meeting:";
const LOOPBACK = "loopback:";

/** Web会議の ID から、マイクと出力の ID（空なら既定）を取り出す。 */
export function meetingParts(id: string | null): { mic: string; output: string } {
  const rest = id?.startsWith(MEETING) ? id.slice(MEETING.length) : "default";
  if (rest === "default") return { mic: "", output: "" };
  const at = rest.indexOf("|");
  return at < 0 ? { mic: rest, output: "" } : { mic: rest.slice(0, at), output: rest.slice(at + 1) };
}

export function meetingId(mic: string, output: string): string {
  return mic === "" && output === "" ? `${MEETING}default` : `${MEETING}${mic}|${output}`;
}

export interface RecordingSourcePickerProps {
  inputDevices: InputDevicesView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
  /** レベルを受け取る（PC の音の「音が出ているか」の表示）。無ければ表示しない。 */
  backend?: Backend;
  /** 拒否されたときの知らせ（無ければ自分で出す）。 */
  onResult?: (result: CommandResult) => void;
  /** 小さく出す（ホームのカード）。切り替えと音の有無だけを並べ、機器の選択はボタンの中にしまう。 */
  compact?: boolean;
}

/** 今の録音の音源（選択が無ければ、PC の音を取れる環境では Web会議、取れなければ既定のマイク）。 */
export function activeSource(inputDevices: InputDevicesView | null) {
  const devices = inputDevices?.devices ?? [];
  const selected = inputDevices?.selected ?? null;
  if (selected ? selected.startsWith(MEETING) : inputDevices?.loopbackSupported) {
    return { device: null, kind: "meeting" as SourceKind, selected };
  }
  const device =
    selected && selected !== MIC_DEFAULT
      ? (devices.find((d) => d.id === selected) ?? null)
      : (devices.find((d) => d.isDefault && !d.loopback) ?? null);
  const kind: SourceKind =
    device?.loopback || selected?.startsWith(LOOPBACK) ? "loopback" : "mic";
  return { device, kind, selected };
}

/**
 * 録音の音源を選ぶ（Web会議 / マイク / PC の音）。選んでいるあいだは入力レベルの確認を自動で回し、
 * 音が出ているかを点滅するバーと文で示す（何も再生していなければ「音が出ていません」）。
 */
export function RecordingSourcePicker({
  inputDevices,
  onCommand,
  backend,
  onResult,
  compact = false,
}: RecordingSourcePickerProps) {
  const [error, setError] = useState<string | null>(null);
  const report = (result: CommandResult) => {
    setError(result.status === "rejected" ? result.message : null);
    onResult?.(result);
  };
  const devices = inputDevices?.devices ?? [];
  const mics = devices.filter((d) => !d.loopback);
  const outputs = devices.filter((d) => d.loopback);
  const supported = inputDevices?.loopbackSupported ?? false;
  const { kind, selected } = activeSource(inputDevices);
  const defaultMic = mics.find((d) => d.isDefault) ?? null;
  const disabled = !inputDevices || Boolean(inputDevices.error);

  // onCommand は呼び出し側で毎回作り直されることがある。依存に入れると
  // 「一覧を取り直す → 一覧が届いて描き直す → また取り直す」が止まらなくなるので、最新を ref で持つ。
  const command = useRef(onCommand);
  command.current = onCommand;

  // 開いたときに一覧を取り直す（抜き差しで変わる）。
  useEffect(() => {
    void command.current({ type: "RequestInputDevices" });
  }, []);

  const choose = (deviceId: string | null) =>
    void onCommand({ type: "SetInputDevice", deviceId }).then(report);

  const switchKind = (next: SourceKind) => {
    if (next === kind) return;
    if (next === "meeting") choose(meetingId("", ""));
    else if (next === "mic") choose(MIC_DEFAULT);
    else if (outputs[0]) choose(outputs[0].id);
  };

  // 音源を選んでいるあいだは（マイク・PC の音とも）レベルの確認を回して「音声があるか」を見せる
  // （閉じたら止める）。
  const metering = Boolean(backend) && !disabled;
  useEffect(() => {
    if (!metering) return;
    void command.current({ type: "SetInputLevelTest", active: true });
    return () => {
      void command.current({ type: "SetInputLevelTest", active: false });
    };
  }, [metering, selected, kind]);

  const loopbackHint = !inputDevices
    ? tr("recordingSourcePicker.loopbackHint")
    : supported
    ? outputs.length === 0
      ? tr("recordingSourcePicker.loopbackHint2")
      : tr("recordingSourcePicker.loopbackHint3")
    : tr("recordingSourcePicker.loopbackHint4");
  const meetingHint = supported
    ? tr("recordingSourcePicker.meetingHint")
    : loopbackHint;
  const parts = meetingParts(selected);
  const chosenOutput = outputs.some((d) => d.id === `${LOOPBACK}${parts.output}`);
  const micOptions = (
    <>
      <option value="">{tr("recordingSourcePicker.micOptionsText", { value: defaultMic ? `（${defaultMic.name}）` : "" })}</option>
      {mics.map((device) => (
        <option key={device.id} value={device.id}>
          {device.name}
          {device.isDefault ? tr("common.defaultMark") : ""}
        </option>
      ))}
    </>
  );
  const refresh = (
    <IconButton
      icon={RefreshCw}
      label={tr("recordingSourcePicker.refreshLabel")}
      outlined
      onClick={() => void onCommand({ type: "RequestInputDevices" })}
    />
  );

  const selectedName =
    kind === "mic" && (selected === null || selected === MIC_DEFAULT)
      ? defaultMic?.name
      : devices.find((d) => d.id === selected)?.name;
  const missing = Boolean(inputDevices?.selectedMissing);
  const meetingName = (id: string, list: typeof devices, fallback: string) =>
    id === "" ? fallback : (list.find((d) => d.id === id || d.id === `${LOOPBACK}${id}`)?.name ?? null);
  /** 小さく出すときの、音が入っているかの行。 */
  const lines: { kind: "mic" | "loopback"; label: string; device: string | null; channel?: number }[] =
    kind === "meeting"
      ? [
          {
            kind: "mic",
            label: tr("recordingSourcePicker.selfLine"),
            device: meetingName(parts.mic, mics, defaultMic?.name ?? ""),
            channel: 0,
          },
          {
            kind: "loopback",
            label: tr("recordingSourcePicker.otherLine"),
            device: meetingName(parts.output, outputs, tr("recordingSourcePicker.text6")),
            channel: 1,
          },
        ]
      : [
          {
            kind,
            label: kind === "mic" ? tr("common.microphone") : tr("common.pcAudio"),
            device: missing ? null : (selectedName ?? ""),
          },
        ];

  const choices = (
    <div className={styles.segmented} role="radiogroup" aria-label={tr("recordingSourcePicker.label")}>
        <button
          type="button"
          role="radio"
          aria-checked={kind === "meeting"}
          className={[styles.segment, kind === "meeting" ? styles.segmentOn : ""].join(" ")}
          disabled={disabled || !supported}
          title={meetingHint}
          onClick={() => switchKind("meeting")}
        >
          <Users size={15} aria-hidden="true" />
          {tr("recordingSourcePicker.text")}
        </button>
        <button
          type="button"
          role="radio"
          aria-checked={kind === "mic"}
          className={[styles.segment, kind === "mic" ? styles.segmentOn : ""].join(" ")}
          disabled={disabled}
          title={tr("recordingSourcePicker.buttonTitle")}
          onClick={() => switchKind("mic")}
        >
          <Mic size={15} aria-hidden="true" />
          {tr("common.microphone")}
        </button>
        <button
          type="button"
          role="radio"
          aria-checked={kind === "loopback"}
          className={[styles.segment, kind === "loopback" ? styles.segmentOn : ""].join(" ")}
          disabled={disabled || !supported || outputs.length === 0}
          title={loopbackHint}
          onClick={() => switchKind("loopback")}
        >
          <MonitorSpeaker size={15} aria-hidden="true" />
          {tr("common.pcAudio")}
        </button>
    </div>
  );
  const meter = !compact && metering;
  const deviceRows = (
    <>
      {kind === "meeting" ? (
        <>
          <div className={styles.row}>
            <label className={styles.part}>
              <span className={styles.partName}>
                <Mic size={14} aria-hidden="true" />
                {tr("recordingSourcePicker.text2")}
              </span>
              <select
                className={styles.select}
                aria-label={tr("recordingSourcePicker.label2")}
                value={parts.mic}
                disabled={disabled}
                onChange={(e) => choose(meetingId(e.target.value, parts.output))}
              >
                {parts.mic !== "" && !mics.some((d) => d.id === parts.mic) && (
                  <option value={parts.mic}>{tr("recordingSourcePicker.text3", { mic: parts.mic })}</option>
                )}
                {micOptions}
              </select>
            </label>
            {meter && backend && <SignalIndicator backend={backend} kind="mic" channel={0} />}
          </div>
          <div className={styles.row}>
            <label className={styles.part}>
              <span className={styles.partName}>
                <MonitorSpeaker size={14} aria-hidden="true" />
                {tr("recordingSourcePicker.text4")}
              </span>
              <select
                className={styles.select}
                aria-label={tr("recordingSourcePicker.label3")}
                value={parts.output}
                disabled={disabled}
                onChange={(e) => choose(meetingId(parts.mic, e.target.value))}
              >
                {parts.output !== "" && !chosenOutput && (
                  <option value={parts.output}>{tr("recordingSourcePicker.text5", { output: parts.output })}</option>
                )}
                <option value="">{tr("recordingSourcePicker.text6")}</option>
                {outputs
                  .filter((d) => d.id !== `${LOOPBACK}default`)
                  .map((device) => (
                    <option key={device.id} value={device.id.slice(LOOPBACK.length)}>
                      {device.name.replace(/^PC の音: /, "")}
                    </option>
                  ))}
              </select>
            </label>
            {meter && backend && (
              <SignalIndicator backend={backend} kind="loopback" channel={1} />
            )}
          </div>
          <div className={styles.row}>
            <p className={styles.hint}>
              {tr("recordingSourcePicker.text7", { meetingHint })}
            </p>
            {refresh}
          </div>
        </>
      ) : (

      <div className={styles.row}>
        <select
          className={styles.select}
          aria-label={kind === "mic" ? tr("recordingSourcePicker.label4") : tr("recordingSourcePicker.label5")}
          value={selected === MIC_DEFAULT ? "" : (selected ?? "")}
          disabled={disabled}
          onChange={(e) => choose(e.target.value === "" ? MIC_DEFAULT : e.target.value)}
        >
          {kind === "mic" ? (
            <>
              {inputDevices?.selectedMissing && selected && (
                <option value={selected}>{tr("recordingSourcePicker.text8", { selected })}</option>
              )}
              {micOptions}
            </>
          ) : (
            <>
              {inputDevices?.selectedMissing && selected && (
                <option value={selected}>{tr("recordingSourcePicker.text9", { selected })}</option>
              )}
              {outputs.map((device) => (
                <option key={device.id} value={device.id}>
                  {device.name}
                </option>
              ))}
            </>
          )}
        </select>
        {refresh}
      </div>
      )}

      {kind === "loopback" && (
        <p className={styles.hint}>{loopbackHint}。</p>
      )}
    </>
  );
  const problem = error && !onResult && (
    <p className={styles.error} role="alert">
      {error}
    </p>
  );

  if (compact) {
    return (
      <div className={`${styles.picker} ${styles.compact}`}>
        {choices}
        <div className={styles.lines}>
          <ul className={styles.lineList}>
            {lines.map((line) => (
              <li
                key={`${kind}-${line.kind}`}
                className={styles.line}
                title={line.device ?? tr("recordingSourcePicker.missing")}
              >
                <span className={styles.lineName}>{line.label}</span>
                {line.device === null ? (
                  <span className={styles.error} role="alert">
                    {tr("recordingSourcePicker.missing")}
                  </span>
                ) : (
                  metering &&
                  backend && (
                    <SignalIndicator backend={backend} kind={line.kind} channel={line.channel} />
                  )
                )}
              </li>
            ))}
          </ul>
          <PopoverButton
            icon={SlidersHorizontal}
            label={tr("recordingSourcePicker.chooseDevice")}
            disabled={disabled}
          >
            {() => <div className={styles.devices}>{deviceRows}</div>}
          </PopoverButton>
        </div>
        {inputDevices?.error && (
          <p className={styles.error} role="alert">
            {tr("inputDevicePanel.text", { error: inputDevices.error })}
          </p>
        )}
        {problem}
      </div>
    );
  }
  return (
    <div className={styles.picker}>
      <div className={styles.top}>
        {choices}
        {metering && backend && kind !== "meeting" && (
          <SignalIndicator key={kind} backend={backend} kind={kind} />
        )}
      </div>
      {deviceRows}
      {problem}
    </div>
  );
}

const SIGNAL_TEXT: Record<SignalState, string> = {
  waiting: tr("recordingSourcePicker.signalTextWaiting"),
  sound: tr("recordingSourcePicker.signalTextSound"),
  silent: tr("recordingSourcePicker.signalTextSilent"),
};

const SILENT_HINT: Record<"mic" | "loopback", string> = {
  mic: tr("recordingSourcePicker.silentHintMic"),
  loopback: tr("recordingSourcePicker.silentHintLoopback"),
};

/**
 * 音声があるか（バーが跳ねる・止まる）を音源の切り替えの右に小さく出す。
 * レベルの購読はこの部品だけで行う。無音のときの案内は補足（title）に回す。
 */
function SignalIndicator({
  backend,
  kind,
  channel,
}: {
  backend: Backend;
  kind: "mic" | "loopback";
  /** 見るチャンネル（Web会議では 0 がマイク、1 が PC の音）。無ければ全部。 */
  channel?: number;
}) {
  const store = useStreamStore(backend);
  const all = useStreamValue(store, (v) => v.inputLevels);
  const levels = channel === undefined ? all : all.slice(channel, channel + 1);
  const lastSoundAt = useRef<number | null>(null);
  const firstLevelAt = useRef<number | null>(null);
  const [now, setNow] = useState(() => Date.now());
  // 音源を切り替えたら測り直す。
  useEffect(() => {
    lastSoundAt.current = null;
    firstLevelAt.current = null;
  }, [kind]);
  // レベルが届かなくなっても表示を進める（無音へ切り替える）。
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(timer);
  }, []);
  const at = Date.now();
  if (levels.length > 0) {
    firstLevelAt.current ??= at;
    if (hasSignal(levels)) lastSoundAt.current = at;
  }
  const state = signalState(lastSoundAt.current, firstLevelAt.current, Math.max(now, at));
  let level = 0;
  for (const value of levels) level = Math.max(level, value);
  const bars = [0.55, 1, 0.75, 0.9, 0.6];
  const source = kind === "mic" ? tr("common.microphone") : tr("common.pcAudio");
  const hint = state === "silent" ? SILENT_HINT[kind] : undefined;
  return (
    <div
      className={[styles.signal, styles[`signal-${state}`]].join(" ")}
      role="status"
      aria-live="polite"
      aria-label={`${source}: ${SIGNAL_TEXT[state]}${hint ? `。${hint}` : ""}`}
      title={hint}
    >
      <span className={styles.bars} aria-hidden="true">
        {bars.map((weight, i) => (
          <span
            key={i}
            className={styles.bar}
            style={{
              transform: `scaleY(${state === "sound" ? Math.max(0.18, Math.min(1, level * weight + 0.12)) : 0.18})`,
            }}
          />
        ))}
      </span>
      <span className={styles.signalTitle}>{SIGNAL_TEXT[state]}</span>
    </div>
  );
}
