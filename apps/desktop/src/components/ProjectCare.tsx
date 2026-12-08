import type {
  BackupsView,
  Command,
  CommandResult,
  ProjectView,
} from "@desktop-asr/contract";
import { Button } from "./Button.tsx";
import styles from "./HomeScreen.module.css";

export interface ProjectCareProps {
  project: ProjectView;
  backups: BackupsView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
}

/** ホームの折りたたみ: 開いているプロジェクトの保存履歴・バックアップ・自動保存（APP-08 / APP-17）。 */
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
                  世代 {rev.generation} · {rev.createdAt}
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
          <h2 className={styles.heading}>プロジェクト Backup</h2>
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
                {item.createdAt} · 世代 {item.generation}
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
        <label className={styles.interval}>
          バックアップ間隔（分）
          <input
            type="number"
            min={10}
            step={10}
            defaultValue={backups?.intervalMinutes ?? 30}
            onBlur={(e) => {
              const minutes = Number(e.target.value);
              if (!Number.isFinite(minutes)) return;
              void onCommand({ type: "SetBackupInterval", minutes });
            }}
          />
        </label>
        <label className={styles.interval}>
          自動保存
          <select
            defaultValue={
              backups?.autosaveMinutes == null
                ? ""
                : String(backups.autosaveMinutes)
            }
            onChange={(e) => {
              const raw = e.target.value;
              const minutes = raw === "" ? null : Number(raw);
              void onCommand({ type: "SetAutosaveInterval", minutes });
            }}
          >
            <option value="">無効（既定）</option>
            {Array.from({ length: 12 }, (_, i) => (i + 1) * 10).map((m) => (
              <option key={m} value={m}>
                {m} 分
              </option>
            ))}
          </select>
        </label>
        <p className={styles.meta}>
          自動保存は保存先のあるプロジェクトだけが対象です。未保存の新規は自動保存しません。
        </p>
      </section>
    </details>
  );
}
