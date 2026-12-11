import type {
  Command,
  CommandResult,
  InputDevicesView,
} from "@desktop-asr/contract";
import { useEffect, useState } from "react";
import { Button } from "./Button.tsx";
import styles from "./InputDevicePanel.module.css";

export interface InputDevicePanelProps {
  inputDevices: InputDevicesView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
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
}: InputDevicePanelProps) {
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    void onCommand({ type: "RequestInputDevices" });
  }, [onCommand]);

  const devices = inputDevices?.devices ?? [];
  const selected = inputDevices?.selected ?? null;
  const fallback = devices.find((d) => d.isDefault) ?? null;
  const active = selected
    ? (devices.find((d) => d.id === selected) ?? null)
    : fallback;

  const choose = (value: string) => {
    void onCommand({
      type: "SetInputDevice",
      deviceId: value === "" ? null : value,
    }).then((result) => {
      setError(result.status === "rejected" ? result.message : null);
    });
  };

  return (
    <section className={styles.panel} aria-label="音声入力デバイス">
      <h2 className={styles.heading}>音声入力デバイス</h2>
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
          。録音はこの形式のまま保存し、認識には 16 kHz・モノラルに変換して使います。
        </p>
      )}
      <p className={styles.meta}>
        次の録音から使います。録音中の入力は変えません。この PC だけの設定です。
      </p>
    </section>
  );
}
