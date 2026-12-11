import type { AudioInspectionView } from "@desktop-asr/contract";
import { useState } from "react";
import { formatDuration } from "../app/format.ts";
import {
  VERDICT_LABEL,
  canImport,
  formatBytes,
  suggestedProjectName,
} from "../app/importFlow.ts";
import { Button } from "./Button.tsx";
import styles from "./ImportScreen.module.css";
import {
  WorkspaceShell,
  type WorkspaceNavHandlers,
} from "./WorkspaceShell.tsx";

export interface ImportScreenProps {
  nav: WorkspaceNavHandlers;
  /** 選んだ音声のパス（未選択なら null）。 */
  path: string | null;
  /** 選んだ音声の検査結果（届くまで null）。 */
  inspection: AudioInspectionView | null;
  /** 保存先（未選択なら null。取り込み後の保存で選ぶ）。 */
  savePath: string | null;
  busy: boolean;
  onChooseFile: () => void;
  onChooseSave: () => void;
  onClearSave: () => void;
  onImport: () => void;
  onOpenBatch: () => void;
  /** 本番はウィンドウへのドロップを Tauri が知らせる（DOM のドロップは使わない）。 */
  nativeDrop?: boolean;
  /** DOM のドロップで拾ったファイル（Mock ではファイル名をパスとして扱う）。 */
  onDropPaths?: (paths: string[]) => void;
}

function Fact({ label, value }: { label: string; value: string }) {
  return (
    <div className={styles.fact}>
      <dt>{label}</dt>
      <dd>{value}</dd>
    </div>
  );
}

/** APP-09 Import Audio: 1. 音声を検査 → 2. 出力先を確認 → 取り込む。 */
export function ImportScreen({
  nav,
  path,
  inspection,
  savePath,
  busy,
  onChooseFile,
  onChooseSave,
  onClearSave,
  onImport,
  onOpenBatch,
  nativeDrop = false,
  onDropPaths,
}: ImportScreenProps) {
  const [dragging, setDragging] = useState(false);
  const checking = path !== null && inspection === null;
  const ready = canImport(inspection);
  const verdictClass =
    inspection === null
      ? styles.badgeInfo
      : ready
        ? styles.badgeOk
        : styles.badgeError;
  const rate = inspection?.sampleRate ?? null;
  return (
    <WorkspaceShell
      active="import"
      nav={nav}
      title="新規プロジェクト"
      description="音声を検証し、新しい .vdoc の保存先を確認します。"
    >
      <section
        className={`${styles.panel} ${dragging ? styles.dropActive : ""}`}
        aria-label="1. 音声ファイル"
        onDragOver={(event) => {
          event.preventDefault();
          setDragging(true);
        }}
        onDragLeave={() => setDragging(false)}
        onDrop={(event) => {
          event.preventDefault();
          setDragging(false);
          if (nativeDrop) return;
          const names = Array.from(event.dataTransfer.files, (f) => f.name);
          if (names.length > 0) onDropPaths?.(names);
        }}
      >
        <h2 className={styles.panelTitle}>1. 音声ファイル</h2>
        <div className={styles.row}>
          <Button variant={path ? "default" : "primary"} onClick={onChooseFile}>
            {path ? "別の音声を選ぶ" : "音声ファイルを選ぶ"}
          </Button>
          <span className={styles.hint}>
            ここへ音声ファイルをドロップしても選べます。複数ファイルはバッチ処理へ送れます。
          </span>
          <Button onClick={onOpenBatch}>複数音声をまとめて取り込む</Button>
        </div>
        {path && (
          <div className={styles.file}>
            <div className={styles.fileHead}>
              <strong>{inspection?.fileName ?? path}</strong>
              <span className={`${styles.badge} ${verdictClass}`} role="status">
                {checking
                  ? "検証中 · 内容・デコーダーを確認中"
                  : VERDICT_LABEL[inspection!.verdict]}
              </span>
            </div>
            {inspection?.message && (
              <p className={ready ? styles.hint : styles.error}>
                {inspection.message}
              </p>
            )}
            {inspection && (
              <dl className={styles.facts}>
                <Fact label="形式" value={inspection.format ?? "—"} />
                <Fact
                  label="長さ"
                  value={
                    inspection.frames !== null && rate
                      ? formatDuration(inspection.frames, rate)
                      : "—"
                  }
                />
                <Fact
                  label="サンプルレート"
                  value={rate ? `${rate / 1000} kHz` : "—"}
                />
                <Fact
                  label="チャンネル"
                  value={
                    inspection.channels !== null
                      ? `${inspection.channels} ch`
                      : "—"
                  }
                />
                <Fact
                  label="サイズ"
                  value={
                    inspection.sizeBytes !== null
                      ? formatBytes(inspection.sizeBytes)
                      : "—"
                  }
                />
              </dl>
            )}
          </div>
        )}
        <p className={styles.note}>
          原本音声は変更しません。新しい .vdoc
          に原本を保持します。取込に失敗しても元のファイルは変更されません。
        </p>
      </section>

      <section className={styles.panel} aria-label="2. 出力先を確認">
        <h2 className={styles.panelTitle}>2. 出力先を確認</h2>
        <dl className={`${styles.facts} ${styles.factsWide}`}>
          <Fact
            label="作成するファイル"
            value={inspection ? suggestedProjectName(inspection.fileName) : "—"}
          />
          <Fact
            label="保存先"
            value={savePath ?? "未選択（取り込んだ後、保存するときに選びます）"}
          />
        </dl>
        <div className={styles.row}>
          <Button onClick={onChooseSave} disabled={!ready}>
            保存先を選ぶ
          </Button>
          {savePath && <Button onClick={onClearSave}>保存先を後で選ぶ</Button>}
          {savePath && (
            <span className={`${styles.badge} ${styles.badgeOk}`}>
              保存先を確認済み
            </span>
          )}
        </div>
        <p className={styles.note}>
          既存ファイルと同名のときは、上書きする前に確認します。
        </p>
      </section>

      <div className={styles.actions}>
        <Button variant="primary" disabled={!ready || busy} onClick={onImport}>
          {savePath ? "取り込んで保存" : "取り込む"}
        </Button>
      </div>
    </WorkspaceShell>
  );
}
