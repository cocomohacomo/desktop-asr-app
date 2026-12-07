import { useState } from "react";
import { Button } from "./Button.tsx";
import styles from "./ConfirmDialog.module.css";
import promptStyles from "./PromptDialog.module.css";

export interface PromptDialogProps {
  title: string;
  body: string;
  label: string;
  initialValue?: string;
  confirmLabel: string;
  onConfirm: (value: string) => void;
  onCancel: () => void;
}

/** パス入力など、契約コマンドへ渡す値を利用者から取る。 */
export function PromptDialog({
  title,
  body,
  label,
  initialValue = "",
  confirmLabel,
  onConfirm,
  onCancel,
}: PromptDialogProps) {
  const [value, setValue] = useState(initialValue);
  return (
    <div className={styles.backdrop} role="presentation">
      <div
        className={styles.dialog}
        role="dialog"
        aria-modal="true"
        aria-labelledby="prompt-title"
        aria-describedby="prompt-body"
      >
        <h2 id="prompt-title" className={styles.title}>
          {title}
        </h2>
        <p id="prompt-body" className={styles.body}>
          {body}
        </p>
        <label className={promptStyles.field}>
          {label}
          <input
            className={promptStyles.input}
            value={value}
            autoFocus
            onChange={(e) => setValue(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && value.trim()) onConfirm(value.trim());
              if (e.key === "Escape") onCancel();
            }}
          />
        </label>
        <div className={styles.actions}>
          <Button onClick={onCancel}>キャンセル</Button>
          <Button
            variant="primary"
            disabled={!value.trim()}
            onClick={() => onConfirm(value.trim())}
          >
            {confirmLabel}
          </Button>
        </div>
      </div>
    </div>
  );
}
