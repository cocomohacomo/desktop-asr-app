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
      <summary>{project.name} の保存履歴とバックアップ</summary>
      <section className={styles.panel} aria-label="保存履歴">
        <h2 className={styles.heading}>保存履歴</h2>
        {(project?.revisions.length ?? 0) === 0 ? (
          <p className={styles.empty}>履歴はまだありません。</p>
        ) : (
          <ul className={styles.list}>
            {project.revisions.map((rev) => (
              <li key={rev.id} className={styles.row}>
                <span>
                  世代 {rev.generation} · {formatDateTime(rev.createdAt)}
                  {rev.note ? ` · ${rev.note}` : ""}
                </span>
                <Button
                  onClick={() =>
                    void onCommand({
                      type: "RestoreRevision",
                      revisionId: rev.id,
                    })
                  }
                >
                  この世代を基点に
                </Button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className={styles.panel} aria-label="バックアップ">
        <div className={styles.headingRow}>
          <h2 className={styles.heading}>プロジェクトのバックアップ</h2>
          <Button
            disabled={!project?.path}
            onClick={() => void onCommand({ type: "BackupProject" })}
          >
            今すぐ作成
          </Button>
        </div>
        <p className={styles.meta}>
          周期 {backups?.intervalMinutes ?? 30} 分
          {backups?.running ? " · 作成中" : ""}
        </p>
        <ul className={styles.list}>
          {(backups?.items ?? []).map((item) => (
            <li key={item.id} className={styles.row}>
              <span>
                {formatDateTime(item.createdAt)} · 世代 {item.generation}
              </span>
              <Button
                onClick={() =>
                  void onCommand({
                    type: "RestoreBackup",
                    backupId: item.id,
                  })
                }
              >
                復元
              </Button>
            </li>
          ))}
        </ul>
        <p className={styles.meta}>
          自動保存とバックアップの間隔は「設定 › 保存とバックアップ」で変えます。
        </p>
      </section>
    </details>
  );
}
