import { t } from "../locales/index.ts";
import type {
  Command,
  CommandResult,
  InputDevicesView,
} from "@desktop-asr/contract";
import { useEffect, useRef, useState } from "react";
import type { Backend } from "../backend/index.ts";
import { toggleChannel } from "../app/inputLevel.ts";
import { useStreamStore, useStreamValue } from "../app/useStreamVisuals.ts";
import { Button } from "./Button.tsx";
import { RecordingSourcePicker, activeSource } from "./RecordingSourcePicker.tsx";
import styles from "./InputDevicePanel.module.css";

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
  names,
}: {
  backend: Backend;
  channels: number[];
  /** チャンネルの名前（無ければ番号）。 */
  names?: string[];
}) {
  const store = useStreamStore(backend);
  const levels = useStreamValue(store, (v) => v.inputLevels);
  return (
    <ul className={styles.meters} aria-label={t("inputDevicePanel.level")}>
      {channels.map((channel, i) => {
        const pct = Math.round((levels[i] ?? 0) * 100);
        const name = names?.[i] ?? `ch ${channel + 1}`;
        return (
          <li key={channel} className={styles.meterRow}>
            <span className={styles.meterLabel}>{name}</span>
            <span
              className={styles.meter}
              role="meter"
              aria-label={t("inputDevicePanel.levelOf", { name })}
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
  return parts.length > 0 ? parts.join(" · ") : t("inputDevicePanel.shape");
}

/** UX-06: 録音の入力デバイスの選択と診断（APP-14 音声入力デバイス）。 */
export function InputDevicePanel({
  inputDevices,
  onCommand,
  backend,
}: InputDevicePanelProps) {
  const [error, setError] = useState<string | null>(null);
  // 画面を離れたら確認を止める（デバイスを開いたままにしない）。
  const testing = inputDevices?.levelTest ?? false;
  const command = useRef(onCommand);
  command.current = onCommand;
  useEffect(() => {
    if (!testing) return;
    return () => {
      void command.current({ type: "SetInputLevelTest", active: false });
    };
  }, [testing]);

  const { device: active, kind } = activeSource(inputDevices);

  const report = (result: CommandResult) =>
    setError(result.status === "rejected" ? result.message : null);
  const meeting = kind === "meeting";
  const total = active?.channels ?? null;
  const selectedChannels = inputDevices?.selectedChannels ?? null;
  const used = meeting
    ? [0, 1]
    : selectedChannels ??
    (total !== null ? Array.from({ length: total }, (_, i) => i) : [0]);

  return (
    <section className={styles.panel} aria-label={t("inputDevicePanel.ariaLabel")}>
      <RecordingSourcePicker
        inputDevices={inputDevices}
        onCommand={onCommand}
        backend={backend}
        onResult={report}
      />
      {inputDevices?.error && (
        <p className={styles.error} role="alert">
          {t("inputDevicePanel.listFailed", { error: inputDevices.error })}
        </p>
      )}
      {inputDevices?.selectedMissing && (
        <p className={styles.error} role="alert">
          {t("inputDevicePanel.selectedMissing")}
        </p>
      )}
      {error && (
        <p className={styles.error} role="alert">
          {error}
        </p>
      )}
      {active && (
        <p className={styles.meta}>
          {t("inputDevicePanel.formatOf", { name: active.name, channels: shape(active.channels, active.sampleRate) })}
        </p>
      )}
      {meeting && (
        <p className={styles.meta}>
          {t("inputDevicePanel.meetingHint")}
        </p>
      )}
      {total !== null && total > 1 && (
        <fieldset className={styles.channels}>
          <legend className={styles.legend}>{t("inputDevicePanel.channel")}</legend>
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
      {backend && kind !== "loopback" && (
        <div className={styles.row}>
          <Button
            aria-pressed={testing}
            title={t("inputDevicePanel.title")}
            disabled={!inputDevices || Boolean(inputDevices.error)}
            onClick={() =>
              void onCommand({
                type: "SetInputLevelTest",
                active: !testing,
              }).then(report)
            }
          >
            {testing ? t("inputDevicePanel.stopCheck") : t("inputDevicePanel.checkLevel")}
          </Button>
        </div>
      )}
      {backend && testing && (
        <LevelMeters
          backend={backend}
          channels={used}
          names={meeting ? [t("common.microphone"), t("common.computerAudio")] : undefined}
        />
      )}
      <p className={styles.meta}>{t("inputDevicePanel.nextRecording")}</p>
    </section>
  );
}
