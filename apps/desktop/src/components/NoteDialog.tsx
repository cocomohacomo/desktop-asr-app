import { t } from "../locales/index.ts";
import { useState } from "react";
import { useShortcutKeys } from "../app/shortcutHints.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import styles from "./NoteDialog.module.css";

export interface NoteDialogProps {
  /** 対象の発話の先頭（本文の抜き出し）と時刻。 */
  excerpt: string;
  heading: string;
  note: string;
  onSave: (heading: string, note: string) => void;
  /** 見出しとメモを消す（まだ付いていなければ渡さない）。 */
  onDelete?: () => void;
  onCancel: () => void;
}

const HEADING_MAX = 120;
const NOTE_MAX = 2000;

/** 発話の見出し（議題の区切り）とメモ（要調査など）を直す。空にすると外す。 */
export function NoteDialog({ excerpt, heading, note, onSave, onDelete, onCancel }: NoteDialogProps) {
  const undoKey = useShortcutKeys("undo");
  const [h, setH] = useState(heading);
  const [n, setN] = useState(note);
  const headingTooLong = [...h].length > HEADING_MAX;
  const noteTooLong = [...n].length > NOTE_MAX;
  return (
    <ConfirmDialog
      title={t("noteDialog.title")}
      body={t("noteDialog.body", { excerpt })}
      confirmLabel={t("common.save")}
      confirmDisabled={headingTooLong || noteTooLong}
      secondaryLabel={t("common.delete")}
      onSecondary={onDelete}
      onCancel={onCancel}
      onConfirm={() => onSave(h.replace(/[\r\n]+/g, " ").trim(), n.trim())}
    >
      <label className={styles.field}>
        <span className={styles.label}>{t("noteDialog.heading")}</span>
        <input
          data-autofocus
          className={styles.input}
          value={h}
          maxLength={HEADING_MAX + 20}
          placeholder={t("noteDialog.headingPlaceholder")}
          onChange={(e) => setH(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.nativeEvent.isComposing && !headingTooLong && !noteTooLong) {
              e.preventDefault();
              onSave(h.trim(), n.trim());
            }
          }}
        />
        {headingTooLong && <span className={styles.error}>{t("noteDialog.headingTooLong", { headingMax: HEADING_MAX })}</span>}
      </label>
      <label className={styles.field}>
        <span className={styles.label}>{t("noteDialog.note")}</span>
        <textarea
          className={styles.textarea}
          value={n}
          rows={3}
          placeholder={t("noteDialog.notePlaceholder")}
          onChange={(e) => setN(e.target.value)}
        />
        {noteTooLong && <span className={styles.error}>{t("noteDialog.noteTooLong", { noteMax: NOTE_MAX })}</span>}
      </label>
      <p className={styles.hint}>{t("noteDialog.deleteHint", { undoKey })}</p>
    </ConfirmDialog>
  );
}
