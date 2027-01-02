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
import { tr } from "../i18n.ts";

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
  /** 1 件のときに付ける題名（任意。文書情報に入る）。 */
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
    <section ref={ref} className={`${ws.panel} ${styles.review}`} aria-label={tr("importReview.label")}>
      <div className={ws.panelHead}>
        <h3 className={ws.panelTitle}>
          {single ? <FileAudio size={18} aria-hidden="true" /> : <Layers size={18} aria-hidden="true" />}
          {single ? tr("importReview.text") : tr("importReview.text2", { count: paths.length })}
        </h3>
        <span className={ws.spacer} />
        <IconButton icon={X} label={tr("importReview.label2")} onClick={onCancel} />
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
              {checking ? tr("importReview.text3") : VERDICT_LABEL[inspection!.verdict]}
            </span>
          </div>
          {inspection?.message && (
            <p className={ready ? styles.hint : styles.error}>{inspection.message}</p>
          )}
          {inspection && (
            <dl className={styles.facts}>
              <Fact label={tr("importReview.label3")} value={inspection.format ?? "—"} />
              <Fact
                label={tr("importReview.label4")}
                value={
                  inspection.frames !== null && rate ? formatDuration(inspection.frames, rate) : "—"
                }
              />
              <Fact label={tr("importReview.label5")} value={rate ? `${rate / 1000} kHz` : "—"} />
              <Fact
                label={tr("importReview.label6")}
                value={inspection.channels !== null ? `${inspection.channels} ch` : "—"}
              />
              <Fact
                label={tr("common.size")}
                value={inspection.sizeBytes !== null ? formatBytes(inspection.sizeBytes) : "—"}
              />
            </dl>
          )}
          <label className={styles.titleField}>
            <span>{tr("importReview.text4")}</span>
            <input
              value={title}
              placeholder={inspection ? suggestedProjectName(inspection.fileName).replace(/\.vdoc$/i, "") : ""}
              maxLength={META_LINE_MAX + 20}
              onChange={(e) => onTitleChange(e.target.value)}
            />
            {titleTooLong && (
              <span className={styles.error}>{tr("importReview.text5", { metaLineMax: META_LINE_MAX })}</span>
            )}
          </label>
        </div>
      )}

      <dl className={`${styles.facts} ${styles.factsWide}`}>
        <Fact
          label={tr("importReview.label7")}
          value={
            !single
              ? tr("importReview.value", { count: paths.length })
              : inspection
                ? suggestedProjectName(inspection.fileName)
                : "—"
          }
        />
        <Fact label={tr("common.destination")} value={savePath ?? "—"} />
      </dl>
      <div className={styles.row}>
        <Button onClick={onChooseSave}>{single ? tr("importReview.text6") : tr("importReview.text7")}</Button>
        {savePath && (saveFallback || inSourceFolder) && (
          <span className={`${styles.badge} ${styles.badgeOk}`}>
            {saveFallback ? tr("importReview.text8") : tr("importReview.text9")}
          </span>
        )}
        <span className={ws.spacer} />
        <Button onClick={onCancel}>{tr("common.undoThis")}</Button>
        <Button
          variant="primary"
          disabled={(single && (!ready || titleTooLong)) || busy}
          onClick={onImport}
        >
          {single ? tr("importReview.text10") : tr("importReview.text11")}
        </Button>
      </div>
      <p className={styles.note}>
        {saveFallback
          ? tr("importReview.text12")
          : tr("importReview.text13")}
      </p>
    </section>
  );
}
