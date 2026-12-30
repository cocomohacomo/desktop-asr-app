import { t } from "../locales/index.ts";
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
  allowEmpty?: boolean;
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
  allowEmpty = false,
  onConfirm,
  onCancel,
}: PromptDialogProps) {
  const [value, setValue] = useState(initialValue);
  const canConfirm = allowEmpty || Boolean(value.trim());
  const submit = () => onConfirm(allowEmpty ? value : value.trim());
  return (
    <div className={styles.backdrop} role="presentation">
      <div
        className={styles.dialog}
        onKeyDown={(e) => {
          if (e.key === "Escape") onCancel();
        }}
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
              if (e.key === "Enter" && canConfirm) submit();
            }}
          />
        </label>
        <div className={styles.actions}>
          <Button onClick={onCancel}>{t("common.cancel")}</Button>
          <Button
            variant="primary"
            disabled={!canConfirm}
            onClick={submit}
          >
            {confirmLabel}
          </Button>
        </div>
      </div>
    </div>
  );
}
