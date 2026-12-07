import type {
  AppDbBackupsView,
  BackupsView,
  Command,
  LeftoverView,
  ProjectView,
  RecoveryView,
} from "@desktop-asr/contract";
import { Button } from "./Button.tsx";
import { LeftoverBanner } from "./LeftoverBanner.tsx";
import { RecoveryBanner } from "./RecoveryBanner.tsx";
import styles from "./HomeScreen.module.css";

export interface HomeScreenProps {
  project: ProjectView | null;
  backups: BackupsView | null;
  leftovers: LeftoverView[];
  recoveries: RecoveryView[];
  appDbBackups: AppDbBackupsView | null;
  onCommand: (command: Command) => Promise<unknown>;
  onNewProject: () => void;
  onOpenProject: () => void;
  onImportAudio: () => void;
  onRecoverLeftover: (leftoverId: string) => void;
  onApplyRecovery: (recoveryId: string) => void;
  onOpenEditor: () => void;
  onOpenLibraries: (tab: "voiceprints" | "dictionaries" | "settings") => void;
  onOpenBatch: () => void;
}

/** APP-08 Home / Projects。 */
export function HomeScreen({
  project,
  backups,
  leftovers,
  recoveries,
  appDbBackups,
  onCommand,
  onNewProject,
  onOpenProject,
  onImportAudio,
  onRecoverLeftover,
  onApplyRecovery,
  onOpenEditor,
  onOpenLibraries,
  onOpenBatch,
}: HomeScreenProps) {
  return (
    <div className={styles.page}>
      <header className={styles.hero}>
        <p className={styles.brand}>desktop-asr</p>
        <h1 className={styles.title}>プロジェクト</h1>
        <p className={styles.lead}>
          .vdoc の作成・開く・音声取り込み。残存データがあれば先に復旧を確認します。
        </p>
        <div className={styles.actions}>
          <Button variant="primary" onClick={onNewProject}>
            新規プロジェクト
          </Button>
          <Button onClick={onOpenProject}>.vdoc を開く</Button>
          <Button onClick={onImportAudio}>音声から作成</Button>
          {project?.path && (
            <Button onClick={onOpenEditor}>編集画面へ</Button>
          )}
          <Button onClick={() => onOpenLibraries("voiceprints")}>話者</Button>
          <Button onClick={() => onOpenLibraries("dictionaries")}>辞書</Button>
          <Button onClick={() => onOpenLibraries("settings")}>設定</Button>
          <Button onClick={onOpenBatch}>バッチ</Button>
        </div>
      </header>

      <RecoveryBanner
        recoveries={recoveries}
        onApply={onApplyRecovery}
        onDefer={(recoveryId) =>
          void onCommand({ type: "DiscardRecoveryLater", recoveryId })
        }
        onDelete={(recoveryId) =>
          void onCommand({ type: "DeleteRecovery", recoveryId })
        }
      />

      <LeftoverBanner
        leftovers={leftovers}
        onCommand={onCommand}
        onRecover={onRecoverLeftover}
      />

      <section className={styles.panel} aria-label="現在のプロジェクト">
        <h2 className={styles.heading}>現在</h2>
        {project?.path || (project && project.name !== "無題") ? (
          <div className={styles.card}>
            <div className={styles.name}>{project.name}</div>
            <div className={styles.path}>{project.path ?? "（未保存）"}</div>
            <div className={styles.meta}>
              {project.dirty ? "未保存の変更あり" : "保存済み"}
              {" · "}
              Revision {project.revisions.length} 件
            </div>
          </div>
        ) : (
          <p className={styles.empty}>開いているプロジェクトはありません。</p>
        )}
      </section>

      <section className={styles.panel} aria-label="保存履歴">
        <h2 className={styles.heading}>保存履歴</h2>
        {(project?.revisions.length ?? 0) === 0 ? (
          <p className={styles.empty}>履歴はまだありません。</p>
        ) : (
          <ul className={styles.list}>
            {project!.revisions.map((rev) => (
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

      <section className={styles.panel} aria-label="アプリDBバックアップ">
        <div className={styles.headingRow}>
          <h2 className={styles.heading}>アプリ管理 DB</h2>
          <Button onClick={() => void onCommand({ type: "BackupAppDb" })}>
            DB をバックアップ
          </Button>
        </div>
        <ul className={styles.list}>
          {(appDbBackups?.items ?? []).map((item) => (
            <li key={item.id} className={styles.row}>
              <span>
                {item.createdAt} · 辞書 {item.dictionaries} / 語 {item.terms}
              </span>
              <Button
                onClick={() =>
                  void onCommand({
                    type: "RestoreAppDb",
                    backupId: item.id,
                  })
                }
              >
                復元
              </Button>
            </li>
          ))}
        </ul>
      </section>
    </div>
  );
}
