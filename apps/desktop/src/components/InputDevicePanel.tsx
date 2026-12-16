import type {
  Command,
  CommandResult,
  InputDevicesView,
} from "@desktop-asr/contract";
import { useEffect, useState } from "react";
import type { Backend } from "../backend/index.ts";
import { toggleChannel } from "../app/inputLevel.ts";
import { useStreamStore, useStreamValue } from "../app/useStreamVisuals.ts";
import { Button } from "./Button.tsx";
import styles from "./InputDevicePanel.module.css";
import ws from "./WorkspaceCards.module.css";

export interface InputDevicePanelProps {
  inputDevices: InputDevicesView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
  /** 入力レベルの確認（A4）で、レベルを受け取る。無ければ確認を出さない。 */
  backend?: Backend;
}

/** チャンネル別の入力レベル（確認中だけ購読する）。 */
function LevelMeters({
  backend,
  channels,
}: {
  backend: Backend;
  channels: number[];
}) {
  const store = useStreamStore(backend);
  const levels = useStreamValue(store, (v) => v.inputLevels);
  return (
    <ul className={styles.meters} aria-label="入力レベル">
      {channels.map((channel, i) => {
        const pct = Math.round((levels[i] ?? 0) * 100);
        return (
          <li key={channel} className={styles.meterRow}>
            <span className={styles.meterLabel}>ch {channel + 1}</span>
            <span
              className={styles.meter}
              role="meter"
              aria-label={`ch ${channel + 1} の入力レベル`}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={pct}
            >
              <span
                className={[
                  styles.meterFill,
                  pct >= 95 ? styles.meterClip : "",
                ].join(" ")}
                style={{ width: `${pct}%` }}
              />
            </span>
          </li>
        );
      })}
    </ul>
  );
}

function shape(channels: number | null, rate: number | null): string {
  const parts = [
    channels !== null ? `${channels} ch` : null,
    rate !== null ? `${rate / 1000} kHz` : null,
  ].filter(Boolean);
  return parts.length > 0 ? parts.join(" · ") : "形式を取得できません";
}

/** UX-06: 録音の入力デバイスの選択と診断（APP-14 音声入力デバイス）。 */
export function InputDevicePanel({
  inputDevices,
  onCommand,
  backend,
}: InputDevicePanelProps) {
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    void onCommand({ type: "RequestInputDevices" });
  }, [onCommand]);
  // 画面を離れたら確認を止める（デバイスを開いたままにしない）。
  const testing = inputDevices?.levelTest ?? false;
  useEffect(() => {
    if (!testing) return;
    return () => {
      void onCommand({ type: "SetInputLevelTest", active: false });
    };
  }, [testing, onCommand]);

  const devices = inputDevices?.devices ?? [];
  const selected = inputDevices?.selected ?? null;
  const fallback = devices.find((d) => d.isDefault) ?? null;
  const active = selected
    ? (devices.find((d) => d.id === selected) ?? null)
    : fallback;

  const report = (result: CommandResult) =>
    setError(result.status === "rejected" ? result.message : null);
  const total = active?.channels ?? null;
  const selectedChannels = inputDevices?.selectedChannels ?? null;
  const used =
    selectedChannels ??
    (total !== null ? Array.from({ length: total }, (_, i) => i) : [0]);

  const choose = (value: string) => {
    void onCommand({
      type: "SetInputDevice",
      deviceId: value === "" ? null : value,
    }).then(report);
  };

  return (
    <section className={ws.panel} aria-label="音声入力デバイス">
      <h2 className={ws.panelTitle}>音声入力デバイス</h2>
      <div className={styles.row}>
        <select
          className={styles.select}
          aria-label="録音に使う入力デバイス"
          value={selected ?? ""}
          disabled={!inputDevices || Boolean(inputDevices.error)}
          onChange={(e) => choose(e.target.value)}
        >
          <option value="">
            OS の既定{fallback ? `（${fallback.name}）` : ""}
          </option>
          {inputDevices?.selectedMissing && selected && (
            <option value={selected}>見つからないデバイス（{selected}）</option>
          )}
          {devices.map((device) => (
            <option key={device.id} value={device.id}>
              {device.name}
              {device.isDefault ? "（既定）" : ""}
            </option>
          ))}
        </select>
        <Button onClick={() => void onCommand({ type: "RequestInputDevices" })}>
          一覧を更新
        </Button>
      </div>
      {inputDevices?.error && (
        <p className={styles.error} role="alert">
          入力デバイスを取得できません: {inputDevices.error}
        </p>
      )}
      {inputDevices?.selectedMissing && (
        <p className={styles.error} role="alert">
          選んだ入力デバイスが見つかりません。接続を確かめるか、別のデバイスを選んでください。このままでは録音を始められません。
        </p>
      )}
      {error && (
        <p className={styles.error} role="alert">
          {error}
        </p>
      )}
      {active && (
        <p className={styles.meta}>
          {active.name}: {shape(active.channels, active.sampleRate)}
          。録音は選んだチャンネルをこの形式のまま保存し、認識には 16 kHz
          に変換して使います（認識モードが mix なら 1 チャンネルにまとめます）。
        </p>
      )}
      {total !== null && total > 1 && (
        <fieldset className={styles.channels}>
          <legend className={styles.legend}>使うチャンネル</legend>
          {Array.from({ length: total }, (_, channel) => (
            <label key={channel} className={styles.channel}>
              <input
                type="checkbox"
                checked={used.includes(channel)}
                onChange={() =>
                  void onCommand({
                    type: "SetInputChannels",
                    channels: toggleChannel(selectedChannels, total, channel),
                  }).then(report)
                }
              />
              ch {channel + 1}
            </label>
          ))}
        </fieldset>
      )}
      {backend && (
        <div className={styles.row}>
          <Button
            aria-pressed={testing}
            disabled={!inputDevices || Boolean(inputDevices.error)}
            onClick={() =>
              void onCommand({
                type: "SetInputLevelTest",
                active: !testing,
              }).then(report)
            }
          >
            {testing ? "確認を止める" : "入力レベルを確認"}
          </Button>
          <span className={styles.meta}>
            録音せずに、選んだデバイス・チャンネルのレベルを表示します。
          </span>
        </div>
      )}
      {backend && testing && <LevelMeters backend={backend} channels={used} />}
      <p className={styles.meta}>
        次の録音から使います。録音中の入力は変えません。この PC だけの設定です。
      </p>
    </section>
  );
}
