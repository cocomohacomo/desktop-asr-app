import type { NoticeItem } from "../app/useDocumentSession.ts";
import styles from "./NoticeStack.module.css";

export interface NoticeStackProps {
  notices: NoticeItem[];
  onDismiss: (id: number) => void;
}

/** Notice イベントの短い通知（保存結果など）。 */
export function NoticeStack({ notices, onDismiss }: NoticeStackProps) {
  if (notices.length === 0) return null;
  return (
    <div className={styles.stack} aria-live="polite">
      {notices.map((notice) => (
        <div
          key={notice.id}
          className={[
            styles.item,
            notice.level === "error" ? styles.error : "",
            notice.level === "warning" ? styles.warning : "",
          ]
            .filter(Boolean)
            .join(" ")}
          role={notice.level === "error" ? "alert" : "status"}
        >
          <span className={styles.code}>{notice.code}</span>
          <span className={styles.message}>{notice.message}</span>
          <button
            type="button"
            className={styles.dismiss}
            onClick={() => onDismiss(notice.id)}
          >
            閉じる
          </button>
        </div>
      ))}
    </div>
  );
}
