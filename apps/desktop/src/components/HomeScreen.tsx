import type {
  BackupsView,
  Command,
  LeftoverView,
  ProjectView,
  RecentProjectView,
  RecoveryView,
} from "@desktop-asr/contract";
import {
  AudioLines,
  BookText,
  CircleAlert,
  CircleCheck,
  FileAudio,
  FilePlus,
  FolderOpen,
  House,
  Layers,
  Lock,
  RotateCw,
  Search,
  Settings,
  SquarePen,
  Users,
  X,
  type LucideIcon,
} from "lucide-react";
import { useState } from "react";
import { formatDateTime } from "../app/format.ts";
import { Button } from "./Button.tsx";
import { IconButton } from "./IconButton.tsx";
import { LeftoverBanner } from "./LeftoverBanner.tsx";
import { RecoveryBanner } from "./RecoveryBanner.tsx";
import styles from "./HomeScreen.module.css";

export interface HomeScreenProps {
  project: ProjectView | null;
  backups: BackupsView | null;
  leftovers: LeftoverView[];
  recoveries: RecoveryView[];
  recentProjects: RecentProjectView[];
  onCommand: (command: Command) => Promise<unknown>;
  onNewProject: () => void;
  onOpenProject: () => void;
  onOpenRecent: (path: string) => void;
  onImportAudio: () => void;
  onRecoverLeftover: (leftoverId: string) => void;
  onApplyRecovery: (recoveryId: string) => void;
  onOpenEditor: () => void;
  onOpenSearch: () => void;
  onOpenLibraries: (tab: "voiceprints" | "dictionaries" | "settings") => void;
  onOpenBatch: () => void;
}

const STATE_BADGE: Record<
  RecentProjectView["state"],
  { label: string; icon: LucideIcon; className: string }
> = {
  available: { label: "利用可能", icon: CircleCheck, className: "badgeOk" },
  readOnly: { label: "読み取り専用", icon: Lock, className: "badgeWarn" },
  unavailable: { label: "アクセス不可", icon: CircleAlert, className: "badgeError" },
};

function NavItem({
  icon: Icon,
  label,
  active = false,
  disabled = false,
  onClick,
}: {
  icon: LucideIcon;
  label: string;
  active?: boolean;
  disabled?: boolean;
  onClick?: () => void;
}) {
  return (
    <button
      type="button"
      className={[styles.navItem, active ? styles.navActive : ""].join(" ")}
      aria-current={active ? "page" : undefined}
      disabled={disabled}
      onClick={onClick}
    >
      <Icon size={16} aria-hidden="true" />
      {label}
    </button>
  );
}

/** APP-08 Home / Projects: 左のナビ・3 つの入口・最近開いたプロジェクト。 */
export function HomeScreen({
  project,
  backups,
  leftovers,
  recoveries,
  recentProjects,
  onCommand,
  onNewProject,
  onOpenProject,
  onOpenRecent,
  onImportAudio,
  onRecoverLeftover,
  onApplyRecovery,
  onOpenEditor,
  onOpenSearch,
  onOpenLibraries,
  onOpenBatch,
}: HomeScreenProps) {
  const [filter, setFilter] = useState("");
  const hasProject = Boolean(project?.path) || Boolean(project && project.name !== "無題");
  const query = filter.trim();
  const rows = recentProjects.filter(
    (r) => !query || r.name.includes(query) || r.folder.includes(query),
  );

  return (
    <div className={styles.shell}>
      <header className={styles.topbar}>
        <span className={styles.app}>Desktop ASR</span>
        <span className={styles.crumb}>ワークスペース</span>
      </header>
      <div className={styles.body}>
        <nav className={styles.nav} aria-label="ワークスペース">
          <p className={styles.navHeading}>ワークスペース</p>
          <NavItem icon={House} label="ホーム" active />
          <NavItem icon={FileAudio} label="音声を取り込む" onClick={onImportAudio} />
          <NavItem icon={Layers} label="バッチ処理" onClick={onOpenBatch} />
          <NavItem
            icon={Search}
            label="検索・履歴"
            disabled={!hasProject}
            onClick={onOpenSearch}
          />
          <NavItem
            icon={Users}
            label="話者ライブラリ"
            onClick={() => onOpenLibraries("voiceprints")}
          />
          <NavItem
            icon={BookText}
            label="辞書ライブラリ"
            onClick={() => onOpenLibraries("dictionaries")}
          />
          <NavItem
            icon={Settings}
            label="設定"
            onClick={() => onOpenLibraries("settings")}
          />
        </nav>

        <main className={styles.page}>
          <div className={styles.pageHead}>
            <div>
              <h1 className={styles.title}>ホーム</h1>
              <p className={styles.lead}>
                プロジェクトを作成するか、既存の .vdoc を開きます。
              </p>
            </div>
            {hasProject && (
              <Button onClick={onOpenEditor}>
                <SquarePen size={14} aria-hidden="true" />
                {project?.name ?? "編集中"} に戻る
              </Button>
            )}
          </div>

          <div className={styles.notices}>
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
          </div>

          <div className={styles.cards}>
            <section className={styles.card}>
              <h2 className={styles.cardTitle}>
                <FilePlus size={18} aria-hidden="true" />
                新規プロジェクト
              </h2>
              <p className={styles.cardText}>
                空の .vdoc を作成して、録音や編集を始めます。
              </p>
              <Button variant="primary" onClick={onNewProject}>
                新規作成
              </Button>
            </section>
            <section className={styles.card}>
              <h2 className={styles.cardTitle}>
                <FolderOpen size={18} aria-hidden="true" />
                既存の .vdoc を開く
              </h2>
              <p className={styles.cardText}>
                ローカルまたは共有フォルダから選択します。
              </p>
              <Button onClick={onOpenProject}>ファイルを開く</Button>
            </section>
            <section className={styles.card}>
              <h2 className={styles.cardTitle}>
                <AudioLines size={18} aria-hidden="true" />
                音声から新規作成
              </h2>
              <p className={styles.cardText}>
                原本を保持したまま、新規プロジェクトへ取り込みます。
              </p>
              <Button onClick={onImportAudio}>音声を選ぶ</Button>
            </section>
          </div>

          <section className={styles.panel} aria-label="最近開いたプロジェクト">
            <div className={styles.panelHead}>
              <h2 className={styles.panelTitle}>最近開いたプロジェクト</h2>
              <span className={styles.spacer} />
              <label className={styles.filter}>
                <Search size={14} aria-hidden="true" />
                <input
                  type="search"
                  placeholder="プロジェクト名で絞り込む"
                  aria-label="プロジェクト名で絞り込む"
                  value={filter}
                  onChange={(e) => setFilter(e.target.value)}
                />
              </label>
              <IconButton
                icon={RotateCw}
                label="状態を調べ直す"
                onClick={() => void onCommand({ type: "RefreshRecentProjects" })}
              />
            </div>
            {recentProjects.length === 0 ? (
              <p className={styles.empty}>
                まだありません。開いたり保存したりしたプロジェクトがここに並びます。
              </p>
            ) : (
              <table className={styles.table}>
                <thead>
                  <tr>
                    <th scope="col">名前</th>
                    <th scope="col">場所</th>
                    <th scope="col">更新日時</th>
                    <th scope="col">状態</th>
                    <th scope="col">操作</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((row) => {
                    const badge = STATE_BADGE[row.state];
                    const BadgeIcon = badge.icon;
                    return (
                      <tr key={row.path}>
                        <td className={styles.name} title={row.path}>
                          {row.name}
                        </td>
                        <td className={styles.folder} title={row.folder}>
                          {row.folder}
                        </td>
                        <td className={styles.date}>
                          {formatDateTime(row.modifiedAt ?? row.openedAt)}
                        </td>
                        <td>
                          <span
                            className={`${styles.badge} ${styles[badge.className] ?? ""}`}
                            title={row.reason}
                          >
                            <BadgeIcon size={12} aria-hidden="true" />
                            {badge.label}
                          </span>
                        </td>
                        <td>
                          <span className={styles.rowActions}>
                            {row.state === "available" && (
                              <Button
                                variant="primary"
                                onClick={() => onOpenRecent(row.path)}
                              >
                                開く
                              </Button>
                            )}
                            {row.state === "readOnly" && (
                              <Button onClick={() => onOpenRecent(row.path)}>
                                閲覧する
                              </Button>
                            )}
                            {row.state === "unavailable" && (
                              <Button
                                onClick={() =>
                                  void onCommand({ type: "RefreshRecentProjects" })
                                }
                              >
                                場所を確認
                              </Button>
                            )}
                            <IconButton
                              icon={X}
                              label="一覧から外す（ファイルは消えません）"
                              onClick={() =>
                                void onCommand({
                                  type: "ForgetRecentProject",
                                  path: row.path,
                                })
                              }
                            />
                          </span>
                        </td>
                      </tr>
                    );
                  })}
                  {rows.length === 0 && (
                    <tr>
                      <td colSpan={5} className={styles.empty}>
                        「{query}」に合うプロジェクトはありません。
                      </td>
                    </tr>
                  )}
                </tbody>
              </table>
            )}
            <p className={styles.note}>
              アクセスできない項目はファイルを変更しません。ドライブや共有先を確認してから開き直します。
            </p>
          </section>

          {project?.path && (
            <details className={styles.details}>
              <summary>
                {project.name} の保存履歴とバックアップ
              </summary>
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
          )}
        </main>
      </div>
    </div>
  );
}
