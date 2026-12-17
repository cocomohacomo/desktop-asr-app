import { useState } from "react";
import { EXPORT_FORMATS, type ExportFormat, type TextOptions } from "../app/transcriptExport.ts";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import styles from "./ExportDialog.module.css";

export interface ExportChoice {
  format: Exclude<ExportFormat, "wav">;
  options: TextOptions;
}

export interface ExportDialogProps {
  /** 本文の発話の数（0 なら書き出せない）。 */
  segmentCount: number;
  /** 保存先を聞いてから書く（無ければブラウザのダウンロード）。 */
  asksPath: boolean;
  onConfirm: (choice: ExportChoice) => void;
  onCancel: () => void;
}

/** 書き出し: 形式を選ぶ → 保存先（または ダウンロード）。音声はコアの対応待ち。 */
export function ExportDialog({ segmentCount, asksPath, onConfirm, onCancel }: ExportDialogProps) {
  const [format, setFormat] = useState<Exclude<ExportFormat, "wav">>("txt");
  const [speakers, setSpeakers] = useState(true);
  const [timestamps, setTimestamps] = useState(false);
  // 話者名・時刻を選べるのは段落の形式だけ（字幕・CSV は常に時刻つき）。
  const paragraphLike = format === "txt" || format === "docx";

  return (
    <ConfirmDialog
      title="書き出し"
      body={`${segmentCount} 件の発話を書き出します。`}
      confirmLabel={asksPath ? "保存先を選ぶ…" : "ダウンロード"}
      confirmDisabled={segmentCount === 0}
      onCancel={onCancel}
      onConfirm={() => onConfirm({ format, options: { speakers, timestamps } })}
    >
      <div className={styles.formats} role="radiogroup" aria-label="形式">
        {EXPORT_FORMATS.map((f) => {
          const disabled = f.format === "wav";
          return (
            <label
              key={f.format}
              className={[styles.format, format === f.format ? styles.chosen : "", disabled ? styles.disabled : ""]
                .filter(Boolean)
                .join(" ")}
            >
              <input
                type="radio"
                name="export-format"
                value={f.format}
                checked={format === f.format}
                disabled={disabled}
                data-autofocus={f.format === "txt" ? "" : undefined}
                onChange={() => f.format !== "wav" && setFormat(f.format)}
              />
              <span className={styles.formatText}>
                <span className={styles.formatLabel}>
                  {f.label}
                  <span className={styles.ext}>.{f.ext}</span>
                </span>
                <span className={styles.formatNote}>{disabled ? "コアの対応待ちです" : f.description}</span>
              </span>
            </label>
          );
        })}
      </div>
      <div className={styles.options} aria-disabled={!paragraphLike}>
        <label className={styles.check}>
          <input
            type="checkbox"
            checked={speakers}
            disabled={!paragraphLike}
            onChange={(e) => setSpeakers(e.target.checked)}
          />
          話者名
        </label>
        <label className={styles.check}>
          <input
            type="checkbox"
            checked={timestamps}
            disabled={!paragraphLike}
            onChange={(e) => setTimestamps(e.target.checked)}
          />
          時刻
        </label>
      </div>
    </ConfirmDialog>
  );
}
