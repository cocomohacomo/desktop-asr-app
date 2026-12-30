import { t } from "../locales/index.ts";
import type {
  BackupsView,
  Command,
  CommandResult,
  ProjectView,
} from "@desktop-asr/contract";
import { formatDateTime } from "../app/format.ts";
import { Button } from "./Button.tsx";
import styles from "./HomeScreen.module.css";

export interface ProjectCareProps {
  project: ProjectView;
  backups: BackupsView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
}

/** ホームの折りたたみ: 開いているプロジェクトの保存履歴とバックアップ（APP-08 / APP-17）。間隔は設定で変える。 */
export function ProjectCare({ project, backups, onCommand }: ProjectCareProps) {
  return (
    <details className={styles.details}>
      <summary>{t("projectCare.title", { name: project.name })}</summary>
      <section className={styles.panel} aria-label={t("projectCare.ariaLabel")}>
        <h2 className={styles.heading}>{t("projectCare.ariaLabel")}</h2>
        {(project?.revisions.length ?? 0) === 0 ? (
          <p className={styles.empty}>{t("projectCare.historyEmpty")}</p>
        ) : (
          <ul className={styles.list}>
            {project.revisions.map((rev) => (
              <li key={rev.id} className={styles.row}>
                <span>
                  {t("projectCare.historyRow", { generation: rev.generation, createdAt: formatDateTime(rev.createdAt), note: rev.note ? ` · ${rev.note}` : "" })}
                </span>
                <Button
                  onClick={() =>
                    void onCommand({
                      type: "RestoreRevision",
                      revisionId: rev.id,
                    })
                  }
                >
                  {t("projectCare.restore")}
                </Button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className={styles.panel} aria-label={t("common.backup")}>
        <div className={styles.headingRow}>
          <h2 className={styles.heading}>{t("projectCare.backups")}</h2>
          <Button
            disabled={!project?.path}
            onClick={() => void onCommand({ type: "BackupProject" })}
          >
            {t("projectCare.backupNow")}
          </Button>
        </div>
        <p className={styles.meta}>
          {t("projectCare.interval", { intervalMinutes: backups?.intervalMinutes ?? 30, state: backups?.running ? t("projectCare.creating") : "" })}
        </p>
        <ul className={styles.list}>
          {(backups?.items ?? []).map((item) => (
            <li key={item.id} className={styles.row}>
              <span>
                {t("projectCare.backupRow", { createdAt: formatDateTime(item.createdAt), generation: item.generation })}
              </span>
              <Button
                onClick={() =>
                  void onCommand({
                    type: "RestoreBackup",
                    backupId: item.id,
                  })
                }
              >
                {t("projectCare.restore")}
              </Button>
            </li>
          ))}
        </ul>
        <p className={styles.meta}>
          {t("projectCare.intervalHint")}
        </p>
      </section>
    </details>
  );
}
