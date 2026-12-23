import type { AudioInspectionView } from "@desktop-asr/contract";
import { FileAudio, Layers, X } from "lucide-react";
import { useEffect, useRef } from "react";
import { formatDuration } from "../app/format.ts";
import {
  VERDICT_LABEL,
  canImport,
  formatBytes,
  sourceFolder,
  suggestedProjectName,
} from "../app/importFlow.ts";
import { META_LINE_MAX } from "../app/projectMetadata.ts";
import { Button } from "./Button.tsx";
import { IconButton } from "./IconButton.tsx";
import styles from "./ImportReview.module.css";
import ws from "./WorkspaceCards.module.css";

export interface ImportReviewProps {
  /** 選んだファイル。 */
  paths: string[];
  /** まとめて（バッチ）作る。1 件でもバッチのカードから選んだときは true。 */
  batch: boolean;
  inspection: AudioInspectionView | null;
  /** 保存先。1 件のときは .vdoc、まとめてのときはフォルダ。 */
  savePath: string | null;
  /** 元のフォルダに書けず、一時フォルダを使っている。 */
  saveFallback: boolean;
  busy: boolean;
  /** 1 件のときに付ける題名（任意。プロジェクト情報に入る）。 */
  title: string;
  onTitleChange: (title: string) => void;
  onChooseSave: () => void;
  onImport: () => void;
  onCancel: () => void;
}

function Fact({ label, value }: { label: string; value: string }) {
  return (
    <div className={styles.fact}>
      <dt>{label}</dt>
      <dd>{value}</dd>
    </div>
  );
}

const baseName = (path: string) => path.split(/[/\\]/).pop() || path;

/**
 * ホームの「新規プロジェクト」で選んだファイルの確認（旧 APP-09 Import Audio）:
 * 1 件なら音声を検査して題名・保存先を確かめ、複数ならバッチの出力先を確かめて始める。
 */
export function ImportReview({
  paths,
  batch,
  inspection,
  savePath,
  saveFallback,
  busy,
  title,
  onTitleChange,
  onChooseSave,
  onImport,
  onCancel,
}: ImportReviewProps) {
  const single = !batch && paths.length === 1;
  const path = single ? (paths[0] ?? null) : null;
  const checking = path !== null && inspection === null;
  const ready = canImport(inspection);
  const verdictClass =
    inspection === null ? styles.badgeInfo : ready ? styles.badgeOk : styles.badgeError;
  const rate = inspection?.sampleRate ?? null;
  const first = paths[0];
  const inSourceFolder =
    first !== undefined && (single ? sourceFolder(savePath ?? "") : savePath) === sourceFolder(first);
  const titleTooLong = [...title].length > META_LINE_MAX;
  // 選んだら確認が見えるところまで送る（カードの下に出るので、画面の外になりやすい）。
  const ref = useRef<HTMLElement>(null);
  useEffect(() => {
    ref.current?.scrollIntoView?.({ block: "nearest", behavior: "smooth" });
  }, [first, paths.length]);
  return (
    <section ref={ref} className={`${ws.panel} ${styles.review}`} aria-label="選んだファイルの確認">
      <div className={ws.panelHead}>
        <h3 className={ws.panelTitle}>
          {single ? <FileAudio size={18} aria-hidden="true" /> : <Layers size={18} aria-hidden="true" />}
          {single ? "ファイルから作成" : `まとめて作成（${paths.length} 件・バッチ処理）`}
        </h3>
        <span className={ws.spacer} />
        <IconButton icon={X} label="選び直す（取り消す）" onClick={onCancel} />
      </div>

      {!single && (
        <ul className={styles.fileList}>
          {paths.map((item) => (
            <li key={item} title={item}>
              {baseName(item)}
            </li>
          ))}
        </ul>
      )}
      {path && (
        <div className={styles.file}>
          <div className={styles.fileHead}>
            <strong>{inspection?.fileName ?? baseName(path)}</strong>
            <span className={`${styles.badge} ${verdictClass}`} role="status">
              {checking ? "検証中 · 内容・デコーダーを確認中" : VERDICT_LABEL[inspection!.verdict]}
            </span>
          </div>
          {inspection?.message && (
            <p className={ready ? styles.hint : styles.error}>{inspection.message}</p>
          )}
          {inspection && (
            <dl className={styles.facts}>
              <Fact label="形式" value={inspection.format ?? "—"} />
              <Fact
                label="長さ"
                value={
                  inspection.frames !== null && rate ? formatDuration(inspection.frames, rate) : "—"
                }
              />
              <Fact label="サンプルレート" value={rate ? `${rate / 1000} kHz` : "—"} />
              <Fact
                label="チャンネル"
                value={inspection.channels !== null ? `${inspection.channels} ch` : "—"}
              />
              <Fact
                label="サイズ"
                value={inspection.sizeBytes !== null ? formatBytes(inspection.sizeBytes) : "—"}
              />
            </dl>
          )}
          <label className={styles.titleField}>
            <span>題名（任意・プロジェクト情報に入ります）</span>
            <input
              value={title}
              placeholder={inspection ? suggestedProjectName(inspection.fileName).replace(/\.vdoc$/i, "") : ""}
              maxLength={META_LINE_MAX + 20}
              onChange={(e) => onTitleChange(e.target.value)}
            />
            {titleTooLong && (
              <span className={styles.error}>{META_LINE_MAX} 文字までです。</span>
            )}
          </label>
        </div>
      )}

      <dl className={`${styles.facts} ${styles.factsWide}`}>
        <Fact
          label="作成するファイル"
          value={
            !single
              ? `${paths.length} 件（1 ファイルごとに 1 つの .vdoc）`
              : inspection
                ? suggestedProjectName(inspection.fileName)
                : "—"
          }
        />
        <Fact label="保存先" value={savePath ?? "—"} />
      </dl>
      <div className={styles.row}>
        <Button onClick={onChooseSave}>{single ? "別の保存先を選ぶ" : "別のフォルダを選ぶ"}</Button>
        {savePath && (saveFallback || inSourceFolder) && (
          <span className={`${styles.badge} ${styles.badgeOk}`}>
            {saveFallback ? "一時フォルダ" : "ファイルと同じフォルダ"}
          </span>
        )}
        <span className={ws.spacer} />
        <Button onClick={onCancel}>取り消す</Button>
        <Button
          variant="primary"
          disabled={(single && (!ready || titleTooLong)) || busy}
          onClick={onImport}
        >
          {single ? "取り込んで編集を始める" : "バッチ処理に追加"}
        </Button>
      </div>
      <p className={styles.note}>
        {saveFallback
          ? "元のフォルダに書き込めないため、一時フォルダに保存します。"
          : "原本は変更せず、新しい .vdoc に保持します。既存ファイルと同名のときは、上書きする前に確認します。"}
      </p>
    </section>
  );
}
