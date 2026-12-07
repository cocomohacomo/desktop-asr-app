import type { CommandResult, StatusView } from "@desktop-asr/contract";
import styles from "./StatusBar.module.css";

export interface StatusBarProps {
  status: StatusView | null;
  lastResult: CommandResult | null;
}

interface Chip {
  key: string;
  label: string;
  tone?: "recording" | "warning" | "error";
}

/** 契約の優先度で StatusBar に出すチップを選ぶ。 */
function buildChips(status: StatusView): Chip[] {
  const chips: Chip[] = [];
  const persistIssue = status.issues.find(
    (i) => i.code.toLowerCase().includes("persist") || i.level === "error",
  );
  if (status.recording.persistence === "failed") {
    chips.push({ key: "persist", label: "音声保全に失敗", tone: "error" });
  } else if (persistIssue) {
    chips.push({
      key: "issue",
      label: persistIssue.message,
      tone: persistIssue.level === "error" ? "error" : "warning",
    });
  }
  if (status.save.state === "failed") {
    chips.push({ key: "save-fail", label: "保存失敗", tone: "error" });
  }
  for (const issue of status.issues) {
    if (chips.some((c) => c.key === "issue")) break;
    if (issue.level === "error") {
      chips.push({ key: "err", label: issue.message, tone: "error" });
    }
  }
  if (status.recording.state === "recording") {
    chips.push({ key: "rec", label: "録音中", tone: "recording" });
  } else if (status.recording.state === "starting") {
    chips.push({ key: "rec-start", label: "録音開始中" });
  }
  if (status.engines.live === "preparing") {
    chips.push({ key: "prep", label: "認識準備中 …" });
  }
  if (status.asr.state === "running") {
    chips.push({
      key: "asr",
      label: status.asr.stage ?? "認識中",
    });
  } else if (status.asr.state === "cancelling") {
    chips.push({ key: "asr-cancel", label: "処理を中止しています" });
  }
  if (status.save.state === "saving") {
    chips.push({ key: "saving", label: "保存中" });
  } else if (status.save.state === "saved") {
    chips.push({ key: "saved", label: "保存済み" });
  } else if (status.save.state === "dirty") {
    chips.push({ key: "dirty", label: "未保存の変更" });
  }
  if (status.batch.running > 0 || status.batch.queued > 0) {
    chips.push({
      key: "batch",
      label: `バッチ 実行${status.batch.running}/待機${status.batch.queued}`,
    });
  }
  if (status.limitedByMemory.length > 0) {
    chips.push({
      key: "mem",
      label: "メモリ制限: 一部機能は録音停止中のみ",
      tone: "warning",
    });
  }
  if (status.recording.persistence === "ok" && status.recording.persistedUntil != null) {
    chips.push({ key: "persist-ok", label: "永続化: 確認済み" });
  }
  return chips.slice(0, 4);
}

/** Header / StatusBar。本文テキストは載せない（R4）。 */
export function StatusBar({ status, lastResult }: StatusBarProps) {
  const chips = status ? buildChips(status) : [];
  return (
    <div className={styles.bar} role="status">
      {chips.map((chip) => (
        <span
          key={chip.key}
          className={[
            styles.chip,
            chip.tone === "recording" ? styles.recording : "",
            chip.tone === "warning" ? styles.warning : "",
            chip.tone === "error" ? styles.error : "",
          ]
            .filter(Boolean)
            .join(" ")}
        >
          {chip.label}
        </span>
      ))}
      {lastResult?.status === "rejected" && (
        <span
          className={styles.alert}
          role="alert"
          title={`内部コード: ${lastResult.code}`}
        >
          {lastResult.message}
        </span>
      )}
    </div>
  );
}
