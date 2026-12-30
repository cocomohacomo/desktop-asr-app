import { useState } from "react";
import { EXPORT_FORMATS, isAudioFormat, type ExportFormat, type TextOptions } from "../app/transcriptExport.ts";
import { updateUiPrefs, useUiPrefs } from "../app/uiPrefs.ts";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import styles from "./ExportDialog.module.css";
import { tr } from "../i18n.ts";

export interface ExportChoice {
  format: ExportFormat;
  options: TextOptions;
  /** 冒頭に文書情報を付ける。 */
  info: boolean;
}

export interface ExportDialogProps {
  /** 本文の発話の数（0 なら書き出せない）。 */
  segmentCount: number;
  /** 文書情報に書いてある項目の名前（無ければ付けられない）。 */
  infoLabels: readonly string[];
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
  infoLabels,
  asksPath,
  audioAvailable,
  aacAvailable,
  onConfirm,
  onCancel,
}: ExportDialogProps) {
  const [format, setFormat] = useState<ExportFormat>("txt");
  const [speakers, setSpeakers] = useState(true);
  const [timestamps, setTimestamps] = useState(false);
  const { exportInfo } = useUiPrefs();
  const audio = isAudioFormat(format);
  const formats = EXPORT_FORMATS.filter((f) => f.format !== "aac" || aacAvailable);
  // 話者名・時刻を選べるのは段落の形式だけ（字幕・CSV は常に時刻つき）。
  const paragraphLike = format === "txt" || format === "md" || format === "docx";

  return (
    <ConfirmDialog
      title={tr("common.export")}
      body={
        audio ? tr("exportDialog.body") : tr("exportDialog.body2", { segmentCount })
      }
      confirmLabel={asksPath || audio ? tr("exportDialog.confirmLabel") : tr("exportDialog.confirmLabel2")}
      confirmDisabled={audio ? !audioAvailable || !asksPath : segmentCount === 0}
      onCancel={onCancel}
      onConfirm={() => onConfirm({ format, options: { speakers, timestamps }, info: exportInfo })}
    >
      <div className={styles.formats} role="radiogroup" aria-label={tr("exportDialog.label")}>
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
                  {disabled ? (audioAvailable ? tr("exportDialog.text") : tr("exportDialog.text2")) : f.description}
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
          {tr("common.speakerName")}
        </label>
        <label className={styles.check}>
          <input
            type="checkbox"
            checked={timestamps}
            disabled={!paragraphLike}
            onChange={(e) => setTimestamps(e.target.checked)}
          />
          {tr("common.time")}
        </label>
        <label className={styles.check}>
          <input
            type="checkbox"
            checked={exportInfo && infoLabels.length > 0}
            disabled={!paragraphLike || infoLabels.length === 0}
            onChange={(e) => updateUiPrefs({ exportInfo: e.target.checked })}
          />
          {tr("exportDialog.text3")}
        </label>
        <span className={styles.optionsNote}>
          {paragraphLike
            ? infoLabels.length > 0
              ? tr("exportDialog.text4", { list: infoLabels.join("・") })
              : tr("exportDialog.text5")
            : format === "srt" || format === "vtt"
              ? tr("exportDialog.text6")
              : tr("exportDialog.text7")}
        </span>
      </div>
    </ConfirmDialog>
  );
}
