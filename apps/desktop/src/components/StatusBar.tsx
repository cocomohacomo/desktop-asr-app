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

export interface StatusBarProps {
  status: StatusView | null;
  lastResult: CommandResult | null;
  /** 録音中の入力レベル（0〜1）。 */
  inputLevel?: number;
  /** 拒否の説明の「次の操作」を実行する（C1）。 */
  onAction?: (action: NoticeAction) => void;
  /** 録音を止めた直後の案内。文字起こしには出さない。 */
  recordingNote?: string | null;
  /** 右端に出す編集の状態（要確認・再生位置など, v3.0 の下の帯）。 */
  children?: ReactNode;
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
      ? "録音の停止を待っています（音声の書き込みに失敗しています。保存先を確かめてください）"
      : "録音の停止を待っています（ここまでの音声はディスクに書き込み済み。終了しても次の起動で復旧できます）";
  }
  switch (status.recording.state) {
    case "recording":
      return "録音中";
    case "paused":
      if (status.recording.autoResume === "waitingForDevice") {
        return "マイクが変わったため一時停止中（入力デバイスを開き直しています）";
      }
      if (status.recording.autoResume === "waitingForSound") {
        return "マイクが変わったため一時停止中（音を検出したら自動で再開します）";
      }
      return "録音を一時停止中（再開すると続けて録ります）";
    case "starting":
      return "録音を開始しています";
    case "stopping":
      return "録音を止めています";
    default:
      return "録音停止";
  }
}

function asrLabel(status: StatusView): string {
  if (status.engines.live === "preparing") return "認識の準備中";
  if (status.engines.live === "error") return "認識を使えません";
  if (status.asr.state === "running") return status.asr.stage ?? "認識中";
  if (status.asr.state === "cancelling") return "認識を中止しています";
  return "認識停止";
}

function offlineEngineLabel(status: StatusView): string | null {
  switch (status.engines.offline) {
    case "released":
      return null;
    case "loading":
      return "再認識エンジン読み込み中";
    case "ready":
      return "再認識エンジン待機中";
    case "busy":
      return "再認識エンジン使用中";
  }
}

function memoryLimitedFeatureLabel(
  key: StatusView["limitedByMemory"][number],
): string {
  switch (key) {
    case "normalization":
      return "正文化";
    case "contextCorrection":
      return "文脈補正";
    case "diarization":
      return "話者識別";
    case "voiceprint":
      return "声紋";
    case "englishModel":
      return "英語モデル";
    case "arrayMode":
      return "音源分離";
    case "hotwordsLive":
      return "ホットワード即時反映";
    case "dictionaryLive":
      return "辞書即時反映";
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
}: StatusBarProps) {
  const stalled = useStopStalled(status?.recording.state === "stopping");
  const rejectAction =
    lastResult?.status === "rejected"
      ? rejectGuide(lastResult.code).action
      : undefined;
  if (!status)
    return (
      <div className={styles.bar} role="status">
        <span className={styles.spacer} />
        {children}
      </div>
    );
  const recording = status.recording.state === "recording";
  const device = status.recording.device
    ? `マイク：${status.recording.device}${status.recording.channels ? ` · ${status.recording.channels} ch` : ""}`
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
      ? `バッチ 実行 ${status.batch.running} · 待機 ${status.batch.queued}`
      : null;
  return (
    <div className={styles.bar} role="status">
      <span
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
        {recordingNote ?? recordingLabel(status, stalled)}
      </span>
      {recording && (
        <span className={styles.level} aria-label={`入力レベル ${levelPct}%`}>
          <span
            className={styles.levelFill}
            style={{ transform: `scaleX(${levelPct / 100})` }}
          />
        </span>
      )}
      {device && <span className={styles.item}>{device}</span>}
      <span className={[styles.item, styles.fixed].join(" ")}>
        {asrLabel(status)}
      </span>
      {batch && <span className={styles.item}>{batch}</span>}
      {offlineEngine && <span className={styles.item}>{offlineEngine}</span>}
      <span className={styles.spacer} />
      {persistFailed && (
        <span className={[styles.item, styles.errorText].join(" ")}>
          <CircleAlert size={14} aria-hidden />
          音声の保全に失敗しました
        </span>
      )}
      {lastResult?.status === "rejected" ? (
        <span
          className={[styles.item, styles.errorText].join(" ")}
          role="alert"
          title={rejectTitle(lastResult.code)}
        >
          <CircleAlert size={14} aria-hidden />
          {lastResult.message}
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
            {issues[0].message}
            {issues.length > 1 && `（ほか ${issues.length - 1} 件）`}
          </span>
        )
      )}
      {status.limitedByMemory.length > 0 && (
        <span
          className={[styles.item, styles.warningText].join(" ")}
          title="メモリが足りないため止めています。ほかのアプリを閉じてメモリを空けると、次の認識の開始時に使えるようになります（詳細は認識設定の「エンジンの状態」）。"
        >
          メモリ制限:{" "}
          {status.limitedByMemory.map(memoryLimitedFeatureLabel).join("、")}
        </span>
      )}
      {children}
    </div>
  );
}
