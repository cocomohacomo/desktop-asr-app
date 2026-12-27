import type {
  Command,
  CommandResult,
  InputDevicesView,
} from "@desktop-asr/contract";
import { Mic, MonitorSpeaker, RefreshCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Backend } from "../backend/index.ts";
import { hasSignal, signalState, type SignalState } from "../app/inputLevel.ts";
import { useStreamStore, useStreamValue } from "../app/useStreamVisuals.ts";
import { IconButton } from "./IconButton.tsx";
import styles from "./RecordingSourcePicker.module.css";

export type SourceKind = "mic" | "loopback";

export interface RecordingSourcePickerProps {
  inputDevices: InputDevicesView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
  /** レベルを受け取る（PC の音の「音が出ているか」の表示）。無ければ表示しない。 */
  backend?: Backend;
  /** 拒否されたときの知らせ（無ければ自分で出す）。 */
  onResult?: (result: CommandResult) => void;
}

/** 今の録音の音源（選択が無ければ OS の既定のマイク）。 */
export function activeSource(inputDevices: InputDevicesView | null) {
  const devices = inputDevices?.devices ?? [];
  const selected = inputDevices?.selected ?? null;
  const device = selected
    ? (devices.find((d) => d.id === selected) ?? null)
    : (devices.find((d) => d.isDefault && !d.loopback) ?? null);
  const kind: SourceKind =
    device?.loopback || selected?.startsWith("loopback:") ? "loopback" : "mic";
  return { device, kind, selected };
}

/**
 * 録音の音源を選ぶ（マイク / PC の音）。PC の音を選んでいるあいだは入力レベルの確認を自動で回し、
 * 音が出ているかを点滅するバーと文で示す（何も再生していなければ「音が出ていません」）。
 */
export function RecordingSourcePicker({
  inputDevices,
  onCommand,
  backend,
  onResult,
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
    if (next === "mic") choose(null);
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
    ? "音源を確認しています"
    : supported
    ? outputs.length === 0
      ? "出力デバイスが見つかりません"
      : "スピーカーやヘッドホンに流れている音（会議アプリ・動画など）を取り込みます"
    : "この OS では PC の音を直接取れません（Windows・macOS で使えます）";

  return (
    <div className={styles.picker}>
      <div className={styles.top}>
      <div className={styles.segmented} role="radiogroup" aria-label="録音の音源">
        <button
          type="button"
          role="radio"
          aria-checked={kind === "mic"}
          className={[styles.segment, kind === "mic" ? styles.segmentOn : ""].join(" ")}
          disabled={disabled}
          onClick={() => switchKind("mic")}
        >
          <Mic size={15} aria-hidden="true" />
          マイク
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
          PC の音
        </button>
      </div>
      {metering && backend && <SignalIndicator backend={backend} kind={kind} />}
      </div>

      <div className={styles.row}>
        <select
          className={styles.select}
          aria-label={kind === "mic" ? "録音に使うマイク" : "音を取る出力デバイス"}
          value={selected ?? ""}
          disabled={disabled}
          onChange={(e) => choose(e.target.value === "" ? null : e.target.value)}
        >
          {kind === "mic" ? (
            <>
              <option value="">
                OS の既定{defaultMic ? `（${defaultMic.name}）` : ""}
              </option>
              {inputDevices?.selectedMissing && selected && (
                <option value={selected}>見つからないデバイス（{selected}）</option>
              )}
              {mics.map((device) => (
                <option key={device.id} value={device.id}>
                  {device.name}
                  {device.isDefault ? "（既定）" : ""}
                </option>
              ))}
            </>
          ) : (
            <>
              {inputDevices?.selectedMissing && selected && (
                <option value={selected}>見つからない出力（{selected}）</option>
              )}
              {outputs.map((device) => (
                <option key={device.id} value={device.id}>
                  {device.name}
                </option>
              ))}
            </>
          )}
        </select>
        <IconButton
          icon={RefreshCw}
          label="一覧を更新"
          outlined
          onClick={() => void onCommand({ type: "RequestInputDevices" })}
        />
      </div>

      {kind === "loopback" && (
        <p className={styles.hint}>{loopbackHint}。</p>
      )}
      {error && !onResult && (
        <p className={styles.error} role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

const SIGNAL_TEXT: Record<SignalState, string> = {
  waiting: "確認中…",
  sound: "音声あり",
  silent: "音声なし",
};

const SILENT_HINT: Record<SourceKind, string> = {
  mic: "マイクに向かって話してください。ミュートやデバイスの選択も確かめてください。",
  loopback: "取り込みたい音声を再生してください。録音中の無音は無音のまま記録します。",
};

/**
 * 音声があるか（バーが跳ねる・止まる）を音源の切り替えの右に小さく出す。
 * レベルの購読はこの部品だけで行う。無音のときの案内は補足（title）に回す。
 */
function SignalIndicator({ backend, kind }: { backend: Backend; kind: SourceKind }) {
  const store = useStreamStore(backend);
  const levels = useStreamValue(store, (v) => v.inputLevels);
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
  const source = kind === "mic" ? "マイク" : "PC の音";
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
