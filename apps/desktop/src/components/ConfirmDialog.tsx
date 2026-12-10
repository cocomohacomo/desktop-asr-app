import { Button } from "./Button.tsx";
import styles from "./ConfirmDialog.module.css";

export interface ConfirmDialogProps {
  title: string;
  body: string;
  confirmLabel: string;
  cancelLabel?: string;
  /** 確定・取消のほかの選択肢（例: 破棄）。 */
  secondaryLabel?: string;
  onSecondary?: () => void;
  /** 対象・変更・取り消しなどの項目（pen.dev APP-16）。 */
  details?: { label: string; text: string }[];
  onConfirm: () => void;
  onCancel: () => void;
}

/** 影響範囲を明示する確認ダイアログ（曖昧な文言だけにしない）。 */
export function ConfirmDialog({
  title,
  body,
  confirmLabel,
  cancelLabel = "キャンセル",
  secondaryLabel,
  onSecondary,
  details,
  onConfirm,
  onCancel,
}: ConfirmDialogProps) {
  return (
    <div className={styles.backdrop} role="presentation">
      <div
        className={styles.dialog}
        role="alertdialog"
        aria-modal="true"
        aria-labelledby="confirm-title"
        aria-describedby="confirm-body"
      >
        <h2 id="confirm-title" className={styles.title}>
          {title}
        </h2>
        <p id="confirm-body" className={styles.body}>
          {body}
        </p>
        {details && details.length > 0 && (
          <dl className={styles.details}>
            {details.map((item) => (
              <div key={item.label} className={styles.detail}>
                <dt>{item.label}</dt>
                <dd>{item.text}</dd>
              </div>
            ))}
          </dl>
        )}
        <div className={styles.actions}>
          <Button onClick={onCancel}>{cancelLabel}</Button>
          {secondaryLabel && onSecondary && (
            <Button onClick={onSecondary}>{secondaryLabel}</Button>
          )}
          <Button variant="primary" onClick={onConfirm}>
            {confirmLabel}
          </Button>
        </div>
      </div>
    </div>
  );
}
