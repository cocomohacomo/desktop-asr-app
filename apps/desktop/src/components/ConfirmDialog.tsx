import { t } from "../locales/index.ts";
import { useEffect, useRef, type ReactNode } from "react";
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
  /** 本文の下に置く入力欄など。`data-autofocus` があれば開いたときそこへ。 */
  children?: ReactNode;
  /** 確定できないとき（入力が足りないなど）。 */
  confirmDisabled?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

/** 影響範囲を明示する確認ダイアログ（曖昧な文言だけにしない）。 */
export function ConfirmDialog({
  title,
  body,
  confirmLabel,
  cancelLabel = t("common.cancel"),
  secondaryLabel,
  onSecondary,
  details,
  children,
  confirmDisabled = false,
  onConfirm,
  onCancel,
}: ConfirmDialogProps) {
  const ref = useRef<HTMLDivElement>(null);
  // 開いたら確定のボタンへ（Enter で確定、Esc で取消）。
  useEffect(() => {
    const root = ref.current;
    (
      root?.querySelector<HTMLElement>("[data-autofocus]") ??
      root?.querySelector<HTMLButtonElement>("[data-confirm]")
    )?.focus({ preventScroll: true });
  }, []);
  return (
    <div className={styles.backdrop} role="presentation">
      <div
        ref={ref}
        onKeyDown={(event) => {
          if (event.key !== "Escape") return;
          event.preventDefault();
          event.stopPropagation();
          onCancel();
        }}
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
        {children}
        <div className={styles.actions}>
          <Button onClick={onCancel}>{cancelLabel}</Button>
          {secondaryLabel && onSecondary && (
            <Button onClick={onSecondary}>{secondaryLabel}</Button>
          )}
          <Button variant="primary" data-confirm disabled={confirmDisabled} onClick={onConfirm}>
            {confirmLabel}
          </Button>
        </div>
      </div>
    </div>
  );
}
