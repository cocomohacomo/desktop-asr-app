import type {
  CommandResult,
  RejectCode,
  StatusView,
} from "@desktop-asr/contract";
import { CircleAlert, Mic, MicOff, Pause, TriangleAlert } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import styles from "./StatusBar.module.css";
import {
  NOTICE_ACTION_LABELS,
  rejectGuide,
  type NoticeAction,
} from "../app/noticeGuide.ts";
import { tr } from "../i18n.ts";

export interface StatusBarProps {
  status: StatusView | null;
  lastResult: CommandResult | null;
  /** 録音中の入力レベル（0〜1）。 */
  inputLevel?: number;
  /** 拒否の説明の「次の操作」を実行する（C1）。 */
  onAction?: (action: NoticeAction) => void;
  /** 録音を止めた直後の案内。文字起こしには出さない。 */
  recordingNote?: string | null;
  /** 編集の状態（要確認・再生位置など, v3.0 の下の帯）。 */
  children?: ReactNode;
  /** 右端に出す、今の操作の案内。入らなければ末尾を省く（全体は載せると出る）。 */
  state?: string;
  /** 確認が必要な知らせの件数。 */
  badge?: ReactNode;
}

/** 録音の停止がこれより長くかかったら、待っていることと音声の保全を知らせる（S3-001）。 */
export const STOP_STALL_MS = 8_000;

/** 停止の要求を受けてから `STOP_STALL_MS` を過ぎたか。 */
function useStopStalled(stopping: boolean): boolean {
  const [stalled, setStalled] = useState(false);
  useEffect(() => {
    setStalled(false);
    if (!stopping) return undefined;
    const timer = window.setTimeout(() => setStalled(true), STOP_STALL_MS);
    return () => window.clearTimeout(timer);
  }, [stopping]);
  return stalled;
}

export function recordingLabel(status: StatusView, stalled: boolean): string {
  if (status.recording.state === "stopping" && stalled) {
    // 停止の要求を受けただけで「停止した」とは見せない。保全できているかで文を分ける。
    return status.recording.persistence === "failed"
      ? tr("statusBar.recordingLabel")
      : tr("statusBar.recordingLabel2");
  }
  switch (status.recording.state) {
    case "recording":
      return tr("common.recordingNow");
    case "paused":
      if (status.recording.autoResume === "waitingForDevice") {
        return tr("statusBar.pausedRecordingLabel");
      }
      if (status.recording.autoResume === "waitingForSound") {
        return tr("statusBar.pausedRecordingLabel2");
      }
      return tr("statusBar.pausedRecordingLabel3");
    case "starting":
      return tr("statusBar.startingRecordingLabel");
    case "stopping":
      return tr("statusBar.stoppingRecordingLabel");
    default:
      return tr("statusBar.recordingLabel3");
  }
}

function asrLabel(status: StatusView): string {
  if (status.engines.live === "preparing") return tr("statusBar.asrLabel");
  if (status.engines.live === "error") return tr("statusBar.asrLabel2");
  if (status.asr.state === "running") return status.asr.stage ?? tr("statusBar.asrLabel3");
  if (status.asr.state === "cancelling") return tr("statusBar.asrLabel4");
  return tr("statusBar.asrLabel5");
}

function offlineEngineLabel(status: StatusView): string | null {
  switch (status.engines.offline) {
    case "released":
      return null;
    case "loading":
      return tr("statusBar.loadingOfflineEngineLabel");
    case "ready":
      return tr("statusBar.readyOfflineEngineLabel");
    case "busy":
      return tr("statusBar.busyOfflineEngineLabel");
  }
}

function memoryLimitedFeatureLabel(
  key: StatusView["limitedByMemory"][number],
): string {
  switch (key) {
    case "normalization":
      return tr("common.normalization");
    case "contextCorrection":
      return tr("statusBar.contextCorrectionMemoryLimitedFeatureLabel");
    case "diarization":
      return tr("common.speakerIdentification");
    case "voiceprint":
      return tr("statusBar.voiceprintMemoryLimitedFeatureLabel");
    case "englishModel":
      return tr("common.englishModel");
    case "arrayMode":
      return tr("statusBar.arrayModeMemoryLimitedFeatureLabel");
    case "hotwordsLive":
      return tr("statusBar.hotwordsLiveMemoryLimitedFeatureLabel");
    case "dictionaryLive":
      return tr("statusBar.dictionaryLiveMemoryLimitedFeatureLabel");
  }
}

/** 拒否の影響・データの状態（ツールチップ）。 */
function rejectTitle(code: RejectCode): string {
  const guide = rejectGuide(code);
  return [guide.impact, guide.preserved].filter(Boolean).join("\n");
}

/** StatusBar（APP-01 v3.0, 画面の下）: 録音・入力・認識の状態と編集の状態を 1 行で。本文は載せない（R4）。保存の状態はヘッダー。 */
export function StatusBar({
  status,
  lastResult,
  inputLevel = 0,
  onAction,
  recordingNote = null,
  children,
  state,
  badge,
}: StatusBarProps) {
  const stalled = useStopStalled(status?.recording.state === "stopping");
  const rejectAction =
    lastResult?.status === "rejected"
      ? rejectGuide(lastResult.code).action
      : undefined;
  const editor = (
    <>
      <div className={styles.editor}>{children}</div>
      {state && (
        <span className={styles.state} title={state}>
          {state}
        </span>
      )}
    </>
  );
  if (!status)
    return (
      <div className={styles.bar} role="status">
        <div className={styles.main}>
          <span className={styles.spacer} />
          {badge}
        </div>
        {editor}
      </div>
    );
  const recording = status.recording.state === "recording";
  const device = status.recording.device
    ? tr("statusBar.device", { device: status.recording.device, value: status.recording.channels ? ` · ${status.recording.channels} ch` : "" })
    : null;
  const levelPct = Math.round(Math.min(1, Math.max(0, inputLevel)) * 100);
  // 問題は重いものから 1 つ（残りは件数）。
  const issues = [...status.issues].sort(
    (a, b) => Number(b.level === "error") - Number(a.level === "error"),
  );
  const persistFailed = status.recording.persistence === "failed";
  const offlineEngine = offlineEngineLabel(status);
  const batch =
    status.batch.running > 0 || status.batch.queued > 0
      ? tr("statusBar.batch", { running: status.batch.running, queued: status.batch.queued })
      : null;
  const recordingText = recordingNote ?? recordingLabel(status, stalled);
  return (
    <div className={styles.bar} role="status">
      <div className={styles.main}>
        <span
          title={device ? `${recordingText}\n${device}` : recordingText}
          className={[styles.item, styles.fixed, recording ? styles.recording : ""].join(
            " ",
          )}
        >
          {recording ? (
            <Mic size={16} aria-hidden />
          ) : status.recording.state === "paused" ? (
            <Pause size={16} aria-hidden />
          ) : (
            <MicOff size={16} aria-hidden />
          )}
          <span className={styles.label}>{recordingText}</span>
        </span>
        {recording && (
          <span className={styles.level} aria-label={tr("statusBar.label", { levelPct })}>
            <span
              className={styles.levelFill}
              style={{ transform: `scaleX(${levelPct / 100})` }}
            />
          </span>
        )}
        {device && <span className={[styles.item, styles.device].join(" ")} title={device}><span className={styles.label}>{device}</span></span>}
        <span className={[styles.item, styles.fixed].join(" ")}>
          <span className={styles.label}>{asrLabel(status)}</span>
        </span>
        {batch && <span className={styles.item}><span className={styles.label}>{batch}</span></span>}
        {offlineEngine && <span className={styles.item}><span className={styles.label}>{offlineEngine}</span></span>}
        <span className={styles.spacer} />
        {persistFailed && (
          <span className={[styles.item, styles.errorText].join(" ")}>
            <CircleAlert size={14} aria-hidden />
            <span className={styles.label}>{tr("statusBar.text")}</span>
          </span>
        )}
        {lastResult?.status === "rejected" ? (
          <span
            className={[styles.item, styles.errorText].join(" ")}
            role="alert"
            title={`${lastResult.message}\n${rejectTitle(lastResult.code)}`}
          >
            <CircleAlert size={14} aria-hidden />
            <span className={styles.label}>{lastResult.message}</span>
            <span className={styles.next}>
              {rejectGuide(lastResult.code).next}
            </span>
            {rejectAction && onAction && (
              <button
                type="button"
                className={styles.action}
                onClick={() => onAction(rejectAction)}
              >
                {NOTICE_ACTION_LABELS[rejectAction]}
              </button>
            )}
          </span>
        ) : (
          issues[0] && (
            <span
              className={[
                styles.item,
                issues[0].level === "error"
                  ? styles.errorText
                  : styles.warningText,
              ].join(" ")}
              title={issues.map((i) => i.message).join("\n")}
            >
              <TriangleAlert size={14} aria-hidden />
              <span className={styles.label}>{issues[0].message}</span>
              {issues.length > 1 && tr("statusBar.text2", { count: issues.length - 1 })}
            </span>
          )
        )}
        {status.limitedByMemory.length > 0 && (
          <span
            className={[styles.item, styles.warningText].join(" ")}
            title={tr("statusBar.title")}
          >
            <span className={styles.label}>{tr("statusBar.text3", { list: status.limitedByMemory.map(memoryLimitedFeatureLabel).join("、") })}</span>
          </span>
        )}
        {badge}
      </div>
      {editor}
    </div>
  );
}
