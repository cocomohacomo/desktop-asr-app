import { noticeTitle, shouldShowNoticeMessage } from "../app/noticeLabels.ts";
import {
  NOTICE_ACTION_LABELS,
  noticeGuide,
  type NoticeAction,
} from "../app/noticeGuide.ts";
import type { NoticeItem } from "../app/useDocumentSession.ts";
import styles from "./NoticeStack.module.css";

export interface NoticeStackProps {
  notices: NoticeItem[];
  onDismiss: (id: number) => void;
  onAcceptTerm?: (notice: NoticeItem) => void;
  /** 説明の「次の操作」を実行する（C1）。無ければボタンを出さない。 */
  onAction?: (action: NoticeAction, notice: NoticeItem) => void;
}

/** Notice イベントの短い通知（利用者向け見出し。コードは title 詳細）。 */
export function NoticeStack({
  notices,
  onDismiss,
  onAcceptTerm,
  onAction,
}: NoticeStackProps) {
  if (notices.length === 0) return null;
  return (
    <div className={styles.stack} aria-live="polite">
      {notices.map((notice) => {
        const title = noticeTitle(notice.code);
        const showMessage = shouldShowNoticeMessage(title, notice.message);
        const guide = noticeGuide(notice.code, notice.level);
        return (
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
            title={`内部コード: ${notice.code}`}
          >
            <div className={styles.body}>
              <span className={styles.title}>{title}</span>
              {showMessage && (
                <span className={styles.message}>{notice.message}</span>
              )}
              {guide && (
                <dl className={styles.guide}>
                  <dt>影響</dt>
                  <dd>{guide.impact}</dd>
                  {guide.preserved && (
                    <>
                      <dt>データ</dt>
                      <dd>{guide.preserved}</dd>
                    </>
                  )}
                  <dt>次の操作</dt>
                  <dd>{guide.next}</dd>
                </dl>
              )}
            </div>
            <div className={styles.actions}>
              {guide?.action && onAction && (
                <button
                  type="button"
                  className={styles.dismiss}
                  onClick={() => onAction(guide.action!, notice)}
                >
                  {NOTICE_ACTION_LABELS[guide.action]}
                </button>
              )}
              {notice.code === "termSuggested" &&
                notice.term &&
                onAcceptTerm && (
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
          </div>
        );
      })}
    </div>
  );
}
