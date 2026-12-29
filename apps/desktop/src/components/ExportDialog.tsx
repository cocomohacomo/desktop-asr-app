import { useState } from "react";
import { EXPORT_FORMATS, isAudioFormat, type ExportFormat, type TextOptions } from "../app/transcriptExport.ts";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import styles from "./ExportDialog.module.css";

export interface ExportChoice {
  format: ExportFormat;
  options: TextOptions;
}

export interface ExportDialogProps {
  /** 本文の発話の数（0 なら書き出せない）。 */
  segmentCount: number;
  /** 保存先を聞いてから書く（無ければブラウザのダウンロード）。 */
  asksPath: boolean;
  /** 音声を書き出せるか（音声があり、録音中でない）。 */
  audioAvailable: boolean;
  /** AAC で書き出せるか（OS の変換を使うので Windows だけ）。 */
  aacAvailable: boolean;
  onConfirm: (choice: ExportChoice) => void;
  onCancel: () => void;
}

/** 書き出し: 形式を選ぶ → 保存先（または ダウンロード）。音声はコアが原本から書く。 */
export function ExportDialog({
  segmentCount,
  asksPath,
  audioAvailable,
  aacAvailable,
  onConfirm,
  onCancel,
}: ExportDialogProps) {
  const [format, setFormat] = useState<ExportFormat>("txt");
  const [speakers, setSpeakers] = useState(true);
  const [timestamps, setTimestamps] = useState(false);
  const audio = isAudioFormat(format);
  const formats = EXPORT_FORMATS.filter((f) => f.format !== "aac" || aacAvailable);
  // 話者名・時刻を選べるのは段落の形式だけ（字幕・CSV は常に時刻つき）。
  const paragraphLike = format === "txt" || format === "md" || format === "docx";

  return (
    <ConfirmDialog
      title="エクスポート"
      body={
        audio ? "録音・取り込んだ音声を書き出します。" : `${segmentCount} 件の発話を書き出します。`
      }
      confirmLabel={asksPath || audio ? "保存先を選ぶ…" : "ダウンロード"}
      confirmDisabled={audio ? !audioAvailable || !asksPath : segmentCount === 0}
      onCancel={onCancel}
      onConfirm={() => onConfirm({ format, options: { speakers, timestamps } })}
    >
      <div className={styles.formats} role="radiogroup" aria-label="形式">
        {formats.map((f) => {
          const disabled = isAudioFormat(f.format) && (!audioAvailable || !asksPath);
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
                onChange={() => setFormat(f.format)}
              />
              <span className={styles.formatText}>
                <span className={styles.formatLabel}>
                  {f.label}
                  <span className={styles.ext}>.{f.ext}</span>
                </span>
                <span className={styles.formatNote}>
                  {disabled ? (audioAvailable ? "保存先を選べないため使えません" : "音声がありません（録音中も不可）") : f.description}
                </span>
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
        <span className={styles.optionsNote}>
          {paragraphLike
            ? "テキスト・Markdown・Word に効きます。"
            : format === "srt" || format === "vtt"
              ? "字幕の分け方は 設定 › コピーと書き出し › 字幕の分け方 で変えます。"
              : "この形式には選べる設定がありません。"}
        </span>
      </div>
    </ConfirmDialog>
  );
}
