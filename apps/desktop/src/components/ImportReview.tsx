import { t } from "../locales/index.ts";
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
    <section ref={ref} className={`${ws.panel} ${styles.review}`} aria-label={t("importReview.ariaLabel")}>
      <div className={ws.panelHead}>
        <h3 className={ws.panelTitle}>
          {single ? <FileAudio size={18} aria-hidden="true" /> : <Layers size={18} aria-hidden="true" />}
          {single ? t("importReview.titleSingle") : t("importReview.titleBatch", { count: paths.length })}
        </h3>
        <span className={ws.spacer} />
        <IconButton icon={X} label={t("importReview.reselect")} onClick={onCancel} />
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
              {checking ? t("importReview.checking") : VERDICT_LABEL[inspection!.verdict]}
            </span>
          </div>
          {inspection?.message && (
            <p className={ready ? styles.hint : styles.error}>{inspection.message}</p>
          )}
          {inspection && (
            <dl className={styles.facts}>
              <Fact label={t("importReview.format")} value={inspection.format ?? "—"} />
              <Fact
                label={t("importReview.duration")}
                value={
                  inspection.frames !== null && rate ? formatDuration(inspection.frames, rate) : "—"
                }
              />
              <Fact label={t("importReview.sampleRate")} value={rate ? `${rate / 1000} kHz` : "—"} />
              <Fact
                label={t("importReview.channels")}
                value={inspection.channels !== null ? `${inspection.channels} ch` : "—"}
              />
              <Fact
                label={t("importReview.size")}
                value={inspection.sizeBytes !== null ? formatBytes(inspection.sizeBytes) : "—"}
              />
            </dl>
          )}
          <label className={styles.titleField}>
            <span>{t("importReview.titleField")}</span>
            <input
              value={title}
              placeholder={inspection ? suggestedProjectName(inspection.fileName).replace(/\.vdoc$/i, "") : ""}
              maxLength={META_LINE_MAX + 20}
              onChange={(e) => onTitleChange(e.target.value)}
            />
            {titleTooLong && (
              <span className={styles.error}>{t("importReview.titleTooLong", { metaLineMax: META_LINE_MAX })}</span>
            )}
          </label>
        </div>
      )}

      <dl className={`${styles.facts} ${styles.factsWide}`}>
        <Fact
          label={t("importReview.output")}
          value={
            !single
              ? t("importReview.value", { count: paths.length })
              : inspection
                ? suggestedProjectName(inspection.fileName)
                : "—"
          }
        />
        <Fact label={t("common.destination")} value={savePath ?? "—"} />
      </dl>
      <div className={styles.row}>
        <Button onClick={onChooseSave}>{single ? t("importReview.otherDestination") : t("importReview.otherFolder")}</Button>
        {savePath && (saveFallback || inSourceFolder) && (
          <span className={`${styles.badge} ${styles.badgeOk}`}>
            {saveFallback ? t("importReview.tempFolder") : t("importReview.sameFolder")}
          </span>
        )}
        <span className={ws.spacer} />
        <Button onClick={onCancel}>{t("importReview.cancel")}</Button>
        <Button
          variant="primary"
          disabled={(single && (!ready || titleTooLong)) || busy}
          onClick={onImport}
        >
          {single ? t("importReview.createAndTranscribe") : t("importReview.addToBatch")}
        </Button>
      </div>
      <p className={styles.note}>
        {saveFallback
          ? t("importReview.tempFolderHint")
          : t("importReview.originalHint")}
      </p>
    </section>
  );
}
