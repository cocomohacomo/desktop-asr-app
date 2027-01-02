import { Bell } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { noticeTitle, shouldShowNoticeMessage } from "../app/noticeLabels.ts";
import {
  NOTICE_ACTION_LABELS,
  noticeGuide,
  type NoticeAction,
} from "../app/noticeGuide.ts";
import {
  ATTENTION_FADE_AFTER_MS,
  FADE_AFTER_MS,
  floatingNotices,
  needsAttention,
} from "../app/noticeQueue.ts";
import type { NoticeItem } from "../app/useDocumentSession.ts";
import styles from "./NoticeStack.module.css";
import { tr } from "../i18n.ts";

export interface NoticeHandlers {
  onDismiss: (id: number) => void;
  onAcceptTerm?: (notice: NoticeItem) => void;
  /** 説明の「次の操作」を実行する（C1）。無ければボタンを出さない。 */
  onAction?: (action: NoticeAction, notice: NoticeItem) => void;
}

export interface NoticeStackProps extends NoticeHandlers {
  notices: NoticeItem[];
  /** 浮かべる時間が過ぎた。 */
  onFade?: (id: number) => void;
}

/** 消える動き（CSS の transition と同じ長さ）。 */
const FADE_MS = 400;

/** 知らせの中身（利用者向け見出し・説明・次の操作。コードは title 詳細）。 */
function NoticeCard({
  notice,
  leaving = false,
  onDismiss,
  onAcceptTerm,
  onAction,
}: NoticeHandlers & { notice: NoticeItem; leaving?: boolean }) {
  const title = noticeTitle(notice.code);
  const showMessage = shouldShowNoticeMessage(title, notice.message);
  const guide = noticeGuide(notice.code, notice.level);
  return (
    <div
      className={[
        styles.item,
        notice.level === "error" ? styles.error : "",
        notice.level === "warning" ? styles.warning : "",
        leaving ? styles.leaving : "",
      ]
        .filter(Boolean)
        .join(" ")}
      role={notice.level === "error" ? "alert" : "status"}
      title={tr("noticeStack.noticeCardTitle", { code: notice.code })}
    >
      <div className={styles.body}>
        <span className={styles.title}>{title}</span>
        {showMessage && <span className={styles.message}>{notice.message}</span>}
        {guide && (
          <dl className={styles.guide}>
            <dt>{tr("noticeStack.noticeCardText")}</dt>
            <dd>{guide.impact}</dd>
            {guide.preserved && (
              <>
                <dt>{tr("noticeStack.noticeCardText2")}</dt>
                <dd>{guide.preserved}</dd>
              </>
            )}
            <dt>{tr("noticeStack.noticeCardText3")}</dt>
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
        {notice.code === "termSuggested" && notice.term && onAcceptTerm && (
          <button type="button" className={styles.dismiss} onClick={() => onAcceptTerm(notice)}>
            {tr("noticeStack.noticeCardText4")}
          </button>
        )}
        <button type="button" className={styles.dismiss} onClick={() => onDismiss(notice.id)}>
          {tr("common.close")}
        </button>
      </div>
    </div>
  );
}

/** 浮かべた知らせ 1 件。時間が過ぎたら消える（held の間は待つ）。 */
function FloatingNotice({
  held,
  onFade,
  ...props
}: NoticeHandlers & { notice: NoticeItem; held: boolean; onFade?: (id: number) => void }) {
  const { notice } = props;
  const [leaving, setLeaving] = useState(false);
  const fade = useRef(onFade);
  fade.current = onFade;
  useEffect(() => {
    setLeaving(false);
    if (held) return undefined;
    const after = needsAttention(notice) ? ATTENTION_FADE_AFTER_MS : FADE_AFTER_MS;
    const leave = window.setTimeout(() => setLeaving(true), after);
    const gone = window.setTimeout(() => fade.current?.(notice.id), after + FADE_MS);
    return () => {
      window.clearTimeout(leave);
      window.clearTimeout(gone);
    };
  }, [held, notice]);
  return <NoticeCard {...props} leaving={leaving} />;
}

/**
 * 右下に浮かべる短い知らせ。時間が過ぎると消え、確認が必要なものは
 * ステータスバーの件数（NoticeBadge）に残る。ポインターを置いている間は消えない。
 */
export function NoticeStack({ notices, onFade, ...handlers }: NoticeStackProps) {
  const [held, setHeld] = useState(false);
  const floating = floatingNotices(notices);
  const empty = floating.length === 0;
  // ポインターの下の知らせを閉じると pointerleave が届かないことがある。
  useEffect(() => {
    if (empty) setHeld(false);
  }, [empty]);
  if (empty) return null;
  return (
    <div
      className={styles.stack}
      aria-live="polite"
      onPointerEnter={() => setHeld(true)}
      onPointerLeave={() => setHeld(false)}
    >
      {floating.map((notice) => (
        <FloatingNotice
          key={notice.id}
          notice={notice}
          held={held}
          onFade={onFade}
          {...handlers}
        />
      ))}
    </div>
  );
}

/**
 * 確認が必要な知らせの件数。押すと一覧を開き、内容を読んで次の操作へ進める。
 * 閉じるまで残る。standalone はステータスバーの無い画面で右下に置く。
 */
export function NoticeBadge({
  notices,
  standalone = false,
  onAction,
  ...handlers
}: NoticeHandlers & { notices: readonly NoticeItem[]; standalone?: boolean }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLSpanElement>(null);
  const items = notices.filter(needsAttention);
  const count = items.length;
  useEffect(() => {
    if (count === 0) setOpen(false);
  }, [count]);
  useEffect(() => {
    if (!open) return undefined;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      event.preventDefault();
      setOpen(false);
    };
    const onDown = (event: MouseEvent) => {
      if (event.target instanceof Node && ref.current?.contains(event.target)) return;
      setOpen(false);
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("mousedown", onDown, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("mousedown", onDown, true);
    };
  }, [open]);
  if (count === 0) return null;
  const failed = items.some((n) => n.level === "error");
  return (
    <span ref={ref} className={standalone ? styles.standalone : undefined}>
      <button
        type="button"
        className={[styles.badge, failed ? styles.badgeError : ""].join(" ")}
        aria-expanded={open}
        title={tr("noticeStack.buttonTitle")}
        onClick={() => setOpen((v) => !v)}
      >
        <Bell size={14} aria-hidden />
        {tr("noticeStack.noticeBadgeText")}<span className={styles.count}>{count}</span>
      </button>
      {open && (
        <div className={styles.panel} role="dialog" aria-label={tr("noticeStack.noticeBadgeLabel")}>
          <div className={styles.panelHead}>
            <span className={styles.title}>{tr("noticeStack.noticeBadgeLabel")}</span>
            {count > 1 && (
              <button
                type="button"
                className={styles.dismiss}
                onClick={() => items.forEach((n) => handlers.onDismiss(n.id))}
              >
                {tr("noticeStack.noticeBadgeText2")}
              </button>
            )}
          </div>
          {[...items].reverse().map((notice) => (
            <NoticeCard
              key={notice.id}
              notice={notice}
              onAction={
                onAction &&
                ((action, item) => {
                  setOpen(false);
                  onAction(action, item);
                })
              }
              {...handlers}
            />
          ))}
        </div>
      )}
    </span>
  );
}
