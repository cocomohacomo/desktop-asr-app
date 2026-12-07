import type { NoticeItem } from "../app/useDocumentSession.ts";
import styles from "./NoticeStack.module.css";

export interface NoticeStackProps {
  notices: NoticeItem[];
  onDismiss: (id: number) => void;
  onAcceptTerm?: (notice: NoticeItem) => void;
}

/** Notice イベントの短い通知（保存結果・用語候補など）。 */
export function NoticeStack({
  notices,
  onDismiss,
  onAcceptTerm,
}: NoticeStackProps) {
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
          {notice.code === "termSuggested" && notice.term && onAcceptTerm && (
            <button
              type="button"
              className={styles.dismiss}
              onClick={() => onAcceptTerm(notice)}
            >
              辞書に追加
            </button>
          )}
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
