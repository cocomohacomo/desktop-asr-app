import { t } from "../locales/index.ts";
import { useEffect, useRef, useState } from "react";
import type { AppInfo, Backend, NoticeFile } from "../backend/Backend.ts";
import { Button } from "./Button.tsx";
import dialog from "./ConfirmDialog.module.css";
import styles from "./AboutPanel.module.css";

const GROUP_LABEL: Record<NoticeFile["group"], string> = {
  app: t("aboutPanel.groupLabelApp"),
  asr: t("aboutPanel.groupLabelAsr"),
};

/**
 * 「このアプリについて」（W3-2・W3-3）: 版、音声認識の版と状態、同梱のライセンス文書。
 * 文書は押すとその場で本文を見せる（外部へは何も送らない）。
 */
export function AboutPanel({ backend }: { backend: Backend }) {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [viewing, setViewing] = useState<{ file: NoticeFile; text: string } | null>(null);

  useEffect(() => {
    let alive = true;
    backend
      .appInfo?.()
      .then((next) => alive && setInfo(next))
      .catch((e: unknown) => alive && setError(String(e)));
    return () => {
      alive = false;
    };
  }, [backend]);

  const open = (file: NoticeFile) => {
    void backend
      .readNotice?.(file.id)
      .then((text) => setViewing({ file, text }))
      .catch((e: unknown) => setError(String(e)));
  };

  if (!info) {
    return <span className={styles.muted}>{error ?? t("common.loading")}</span>;
  }
  const groups = (["app", "asr"] as const).map((group) => ({
    group,
    files: info.notices.filter((n) => n.group === group),
  }));
  return (
    <div className={styles.about}>
      <dl className={styles.facts}>
        <div>
          <dt>{t("aboutPanel.version")}</dt>
          <dd>{info.version}</dd>
        </div>
        <div>
          <dt>{t("aboutPanel.speechRecognition")}</dt>
          <dd>
            {info.asrVersion
              ? `sherpa-embed-asr ${info.asrVersion}`
              : (info.asrProblem ?? t("aboutPanel.unavailable"))}
          </dd>
        </div>
      </dl>
      {groups.map(({ group, files }) => (
        <div key={group} className={styles.group}>
          <span className={styles.groupTitle}>{t("aboutPanel.license", { groupLabel: GROUP_LABEL[group] })}</span>
          {files.length === 0 ? (
            <span className={styles.muted}>{t("aboutPanel.documentsMissing")}</span>
          ) : (
            <ul className={styles.files}>
              {files.map((file) => (
                <li key={file.id}>
                  <button type="button" className={styles.file} onClick={() => open(file)}>
                    {file.name}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      ))}
      {error && <span className={styles.error}>{error}</span>}
      {viewing && (
        <NoticeViewer
          title={viewing.file.name}
          text={viewing.text}
          onClose={() => setViewing(null)}
        />
      )}
    </div>
  );
}

function NoticeViewer({
  title,
  text,
  onClose,
}: {
  title: string;
  text: string;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  // 開いたら「閉じる」へ（Esc・Enter で閉じられる）。
  useEffect(() => {
    ref.current?.querySelector<HTMLButtonElement>("[data-close]")?.focus({ preventScroll: true });
  }, []);
  return (
    <div className={dialog.backdrop} role="presentation">
      <div
        ref={ref}
        className={[dialog.dialog, styles.viewer].join(" ")}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        onKeyDown={(event) => {
          if (event.key !== "Escape") return;
          event.preventDefault();
          event.stopPropagation();
          onClose();
        }}
      >
        <h2 className={dialog.title}>{title}</h2>
        <pre className={styles.text} tabIndex={0}>
          {text}
        </pre>
        <div className={dialog.actions}>
          <Button data-close onClick={onClose}>
            {t("common.close")}
          </Button>
        </div>
      </div>
    </div>
  );
}
