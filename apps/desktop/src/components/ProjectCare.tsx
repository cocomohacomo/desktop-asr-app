import type {
  BackupsView,
  Command,
  CommandResult,
  ProjectView,
} from "@desktop-asr/contract";
import { formatDateTime } from "../app/format.ts";
import { Button } from "./Button.tsx";
import styles from "./HomeScreen.module.css";
import { tr } from "../i18n.ts";

export interface ProjectCareProps {
  project: ProjectView;
  backups: BackupsView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
}

/** ホームの折りたたみ: 開いているプロジェクトの保存履歴とバックアップ（APP-08 / APP-17）。間隔は設定で変える。 */
export function ProjectCare({ project, backups, onCommand }: ProjectCareProps) {
  return (
    <details className={styles.details}>
      <summary>{tr("projectCare.text", { name: project.name })}</summary>
      <section className={styles.panel} aria-label={tr("common.saveHistory")}>
        <h2 className={styles.heading}>{tr("common.saveHistory")}</h2>
        {(project?.revisions.length ?? 0) === 0 ? (
          <p className={styles.empty}>{tr("projectCare.text2")}</p>
        ) : (
          <ul className={styles.list}>
            {project.revisions.map((rev) => (
              <li key={rev.id} className={styles.row}>
                <span>
                  {tr("projectCare.text3", { generation: rev.generation, dateTime: formatDateTime(rev.createdAt), value: rev.note ? ` · ${rev.note}` : "" })}
                </span>
                <Button
                  onClick={() =>
                    void onCommand({
                      type: "RestoreRevision",
                      revisionId: rev.id,
                    })
                  }
                >
                  {tr("projectCare.text4")}
                </Button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className={styles.panel} aria-label={tr("common.backup")}>
        <div className={styles.headingRow}>
          <h2 className={styles.heading}>{tr("projectCare.text5")}</h2>
          <Button
            disabled={!project?.path}
            onClick={() => void onCommand({ type: "BackupProject" })}
          >
            {tr("projectCare.text6")}
          </Button>
        </div>
        <p className={styles.meta}>
          {tr("projectCare.text8", { intervalMinutes: backups?.intervalMinutes ?? 30, value: backups?.running ? tr("projectCare.text7") : "" })}
        </p>
        <ul className={styles.list}>
          {(backups?.items ?? []).map((item) => (
            <li key={item.id} className={styles.row}>
              <span>
                {tr("projectCare.text9", { dateTime: formatDateTime(item.createdAt), generation: item.generation })}
              </span>
              <Button
                onClick={() =>
                  void onCommand({
                    type: "RestoreBackup",
                    backupId: item.id,
                  })
                }
              >
                {tr("projectCare.text4")}
              </Button>
            </li>
          ))}
        </ul>
        <p className={styles.meta}>
          {tr("projectCare.text10")}
        </p>
      </section>
    </details>
  );
}
