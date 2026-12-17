import type {
  AudioInspectionView,
  Command,
  CommandResult,
  InputDevicesView,
} from "@desktop-asr/contract";
import type { Backend } from "../backend/index.ts";
import { RecordingSourcePicker } from "./RecordingSourcePicker.tsx";
import { FileAudio, Film, Mic } from "lucide-react";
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
import ws from "./WorkspaceCards.module.css";
import {
  WorkspaceShell,
  type WorkspaceNavHandlers,
} from "./WorkspaceShell.tsx";

export interface ImportScreenProps {
  nav: WorkspaceNavHandlers;
  /** 選んだファイル。1件なら検査、複数ならまとめて取り込む。 */
  paths: string[];
  /** 1件のときのパス（未選択・複数のときは null）。 */
  path: string | null;
  inspection: AudioInspectionView | null;
  /** 保存先。1件のときは .vdoc、複数のときはフォルダ。 */
  savePath: string | null;
  /** 元のフォルダに書けず、一時フォルダを使っている。 */
  saveFallback: boolean;
  busy: boolean;
  onStartRecording: () => void;
  /** 録音の音源（マイク / PC の音）を選ぶ。無ければ選択を出さない。 */
  inputDevices?: InputDevicesView | null;
  onCommand?: (command: Command) => Promise<CommandResult>;
  backend?: Backend;
  onChooseAudio: () => void;
  onChooseVideo: () => void;
  onChooseSave: () => void;
  onImport: () => void;
  nativeDrop?: boolean;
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
  paths,
  path,
  inspection,
  savePath,
  saveFallback,
  busy,
  onStartRecording,
  inputDevices = null,
  onCommand,
  backend,
  onChooseAudio,
  onChooseVideo,
  onChooseSave,
  onImport,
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
      title="音声を取り込む"
      description="録音するか、音声または動画を選んで新しいプロジェクトを作ります。"
    >
      <div className={ws.cards}>
        <section className={ws.card}>
          <h2 className={ws.cardTitle}>
            <Mic size={18} aria-hidden="true" />
            録音を開始する
          </h2>
          <p className={ws.cardText}>
            空のプロジェクトを作り、すぐに録音を始めます。PC の音を選ぶと、会議アプリや動画の音をそのまま文字起こしできます。
          </p>
          {onCommand && (
            <RecordingSourcePicker
              inputDevices={inputDevices}
              onCommand={onCommand}
              backend={backend}
            />
          )}
          <Button className={ws.cardAction} variant="primary" onClick={onStartRecording}>
            録音を開始
          </Button>
        </section>
        <section className={ws.card}>
          <h2 className={ws.cardTitle}>
            <FileAudio size={18} aria-hidden="true" />
            音声ファイルを選ぶ
          </h2>
          <p className={ws.cardText}>
            複数の音声を選べます。保存先はそのファイルのフォルダです。
          </p>
          <Button className={ws.cardAction} onClick={onChooseAudio}>
            音声を選ぶ
          </Button>
        </section>
        <section className={ws.card}>
          <h2 className={ws.cardTitle}>
            <Film size={18} aria-hidden="true" />
            動画ファイルを選ぶ
          </h2>
          <p className={ws.cardText}>
            複数の動画を選べます。音声を取り出して取り込みます。
          </p>
          <Button className={ws.cardAction} onClick={onChooseVideo}>
            動画を選ぶ
          </Button>
        </section>
      </div>

      <section
        className={`${ws.panel} ${dragging ? styles.dropActive : ""}`}
        aria-label="選んだファイル"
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
        <h2 className={ws.panelTitle}>選んだファイル</h2>
        {paths.length === 0 && (
          <p className={styles.hint}>
            カードから選ぶか、ここへファイルをドロップできます。
          </p>
        )}
        {paths.length > 1 && (
          <ul className={styles.fileList}>
            {paths.map((item) => (
              <li key={item}>{item.split(/[/\\]/).pop() || item}</li>
            ))}
          </ul>
        )}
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

      <section className={ws.panel} aria-label="出力先">
        <h2 className={ws.panelTitle}>出力先</h2>
        <dl className={`${styles.facts} ${styles.factsWide}`}>
          <Fact
            label="作成するファイル"
            value={
              paths.length > 1
                ? `${paths.length} 件`
                : inspection
                  ? suggestedProjectName(inspection.fileName)
                  : "—"
            }
          />
          <Fact
            label="保存先"
            value={
              savePath ??
              "ファイルを選ぶと、そのフォルダが保存先になります"
            }
          />
        </dl>
        <div className={styles.row}>
          <Button onClick={onChooseSave} disabled={paths.length === 0}>
            別の保存先を選ぶ
          </Button>
          {savePath && (
            <span className={`${styles.badge} ${styles.badgeOk}`}>
              {saveFallback ? "一時フォルダ" : "ファイルと同じフォルダ"}
            </span>
          )}
        </div>
        <p className={styles.note}>
          {saveFallback
            ? "元のフォルダに書き込めないため、一時フォルダに保存します。"
            : "保存先は選んだファイルのフォルダです。書けないときは一時フォルダを使います。既存ファイルと同名のときは、上書きする前に確認します。"}
        </p>
      </section>

      <div className={styles.actions}>
        <Button
          variant="primary"
          disabled={paths.length === 0 || (paths.length === 1 && !ready) || busy}
          onClick={onImport}
        >
          {paths.length > 1 ? "まとめて取り込む" : "取り込む"}
        </Button>
      </div>
    </WorkspaceShell>
  );
}
