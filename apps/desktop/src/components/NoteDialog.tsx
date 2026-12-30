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
      title="見出し・メモ"
      body={`対象: ${excerpt}`}
      confirmLabel="保存"
      confirmDisabled={headingTooLong || noteTooLong}
      secondaryLabel="削除"
      onSecondary={onDelete}
      onCancel={onCancel}
      onConfirm={() => onSave(h.replace(/[\r\n]+/g, " ").trim(), n.trim())}
    >
      <label className={styles.field}>
        <span className={styles.label}>見出し（この発話の前に区切りを入れます）</span>
        <input
          data-autofocus
          className={styles.input}
          value={h}
          maxLength={HEADING_MAX + 20}
          placeholder="例: 議題 2 予算"
          onChange={(e) => setH(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.nativeEvent.isComposing && !headingTooLong && !noteTooLong) {
              e.preventDefault();
              onSave(h.trim(), n.trim());
            }
          }}
        />
        {headingTooLong && <span className={styles.error}>{HEADING_MAX} 文字までです。</span>}
      </label>
      <label className={styles.field}>
        <span className={styles.label}>メモ（見出しの後ろに「■見出し:メモ」の形で出ます）</span>
        <textarea
          className={styles.textarea}
          value={n}
          rows={3}
          placeholder="例: 固有名詞を要確認"
          onChange={(e) => setN(e.target.value)}
        />
        {noteTooLong && <span className={styles.error}>{NOTE_MAX} 文字までです。</span>}
      </label>
      <p className={styles.hint}>「削除」は、見出しとメモを両方消します。片方だけなら、その欄を空にして保存します。「元に戻す」{undoKey}で戻せます。</p>
    </ConfirmDialog>
  );
}
