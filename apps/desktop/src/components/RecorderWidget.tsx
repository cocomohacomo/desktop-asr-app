import { AppWindow, Mic, MonitorSpeaker, Square } from "lucide-react";
import { useEffect, useState } from "react";
import type { Backend } from "../backend/index.ts";
import { formatShort } from "../app/format.ts";
import { useDocumentSession } from "../app/useDocumentSession.ts";
import { useStreamStore, useStreamValue } from "../app/useStreamVisuals.ts";
import { latestLine, recordingActive, recordingWord } from "../app/windowStatus.ts";
import { activeSource } from "./RecordingSourcePicker.tsx";
import styles from "./RecorderWidget.module.css";

export interface RecorderWidgetProps {
  backend: Backend;
}

/**
 * 録音のミニウィンドウ（常に手前の小窓）。録音・停止、録音時間、最新の 1 行を見せる。
 * 主のウィンドウとは別に購読する（同じコアの状態が届く）。
 */
export function RecorderWidget({ backend }: RecorderWidgetProps) {
  const session = useDocumentSession(backend);
  const stream = useStreamStore(backend);
  const capturedUntil = useStreamValue(stream, (v) => v.capturedUntil);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    // 音源（マイク / PC の音）の表示に使う。
    void backend.invoke({ type: "RequestInputDevices" });
  }, [backend]);

  const state = session.status?.recording.state ?? "idle";
  const recording = state === "recording";
  const busy = state === "starting" || state === "stopping";
  const active = recordingActive(state);
  const rate = session.document?.audio?.sampleRate ?? 16_000;
  const source = activeSource(session.inputDevices);
  const loopback = source.kind === "loopback";
  const line = latestLine(session.document, session.partial);
  const readOnly = Boolean(session.project?.readOnly);

  const toggle = () => {
    setError(null);
    void session
      .run({ type: recording ? "StopRecording" : "StartRecording" })
      .then((result) => {
        if (result.status === "rejected") {
          setError(result.message);
          // 保存の確認など、本体の画面で決めることがある。
          void backend.showMainWindow?.();
        }
      });
  };

  return (
    <div
      className={[styles.widget, active ? styles.active : ""].join(" ")}
      data-state={state}
    >
      <div className={styles.row}>
        <button
          type="button"
          className={[styles.record, recording ? styles.stop : ""].join(" ")}
          onClick={toggle}
          disabled={busy || (!recording && readOnly)}
          aria-label={recording ? "録音を止める" : "録音を始める"}
          title={recording ? "録音を止める" : "録音を始める"}
        >
          {recording ? <Square size={16} fill="currentColor" /> : <Mic size={18} />}
        </button>
        <div className={styles.meta}>
          <span className={styles.time} aria-label="録音時間">
            {formatShort(capturedUntil, rate)}
          </span>
          <span className={styles.state}>
            {recording && <span className={styles.dot} aria-hidden="true" />}
            {recordingWord(state)}
            <span className={styles.source}>
              {loopback ? (
                <MonitorSpeaker size={12} aria-hidden="true" />
              ) : (
                <Mic size={12} aria-hidden="true" />
              )}
              {loopback ? "PC の音" : "マイク"}
            </span>
          </span>
        </div>
        {backend.showMainWindow && (
          <button
            type="button"
            className={styles.icon}
            onClick={() => void backend.showMainWindow?.()}
            aria-label="本体のウィンドウを開く"
            title="本体のウィンドウを開く"
          >
            <AppWindow size={16} />
          </button>
        )}
      </div>
      <p
        className={[styles.line, line?.pending ? styles.pending : ""].join(" ")}
        // 確定前の文は細かく変わるので読み上げない（確定した 1 行だけ読む）。
        aria-live={line?.pending ? "off" : "polite"}
        title={line?.text}
      >
        <span className={styles.lineText} dir="ltr">
          {error ??
            line?.text ??
            (active
              ? "話し始めると、ここに文字が出ます。"
              : "録音を始めると、ここに最新の 1 行が出ます。")}
        </span>
      </p>
    </div>
  );
}
