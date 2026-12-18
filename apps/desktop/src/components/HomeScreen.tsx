import type {
  CommandResult,
  BackupsView,
  Command,
  LeftoverView,
  ProjectView,
  RecentProjectView,
  RecoveryView,
  ProjectSearchResult,
} from "@desktop-asr/contract";
import {
  AudioLines,
  CircleAlert,
  CircleCheck,
  FilePlus,
  FolderOpen,
  Lock,
  RotateCw,
  Search,
  X,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useState } from "react";
import { formatDateTime } from "../app/format.ts";
import { Button } from "./Button.tsx";
import { IconButton } from "./IconButton.tsx";
import { LeftoverBanner } from "./LeftoverBanner.tsx";
import { ProjectCare } from "./ProjectCare.tsx";
import { RecoveryBanner } from "./RecoveryBanner.tsx";
import styles from "./HomeScreen.module.css";
import ws from "./WorkspaceCards.module.css";
import {
  WorkspaceShell,
  type WorkspaceNavHandlers,
} from "./WorkspaceShell.tsx";

export interface HomeScreenProps {
  project: ProjectView | null;
  backups: BackupsView | null;
  leftovers: LeftoverView[];
  recoveries: RecoveryView[];
  recentProjects: RecentProjectView[];
  /** 本文の横断検索の結果（SearchProjects の答え）。 */
  projectSearch?: { query: string; results: ProjectSearchResult[] } | null;
  onCommand: (command: Command) => Promise<CommandResult>;
  onNewProject: () => void;
  onOpenProject: () => void;
  onOpenRecent: (path: string) => void;
  onImportAudio: () => void;
  onRecoverLeftover: (leftoverId: string) => void;
  onApplyRecovery: (recoveryId: string) => void;
  nav: WorkspaceNavHandlers;
}

const STATE_BADGE: Record<
  RecentProjectView["state"],
  { label: string; icon: LucideIcon; className: string }
> = {
  available: { label: "利用可能", icon: CircleCheck, className: "badgeOk" },
  readOnly: { label: "読み取り専用", icon: Lock, className: "badgeWarn" },
  unavailable: {
    label: "アクセス不可",
    icon: CircleAlert,
    className: "badgeError",
  },
};

/** APP-08 Home / Projects: 左のナビ・3 つの入口・最近開いたプロジェクト。 */
export function HomeScreen({
  project,
  backups,
  leftovers,
  recoveries,
  recentProjects,
  projectSearch = null,
  onCommand,
  onNewProject,
  onOpenProject,
  onOpenRecent,
  onImportAudio,
  onRecoverLeftover,
  onApplyRecovery,
  nav,
}: HomeScreenProps) {
  const [filter, setFilter] = useState("");
  const query = filter.trim();
  const rows = recentProjects.filter(
    (r) => !query || r.name.includes(query) || r.folder.includes(query),
  );
  // 2 文字以上なら、最近のプロジェクトの本文も探す（打ち終わるのを少し待つ）。
  const searchable = query.length >= 2;
  useEffect(() => {
    if (!searchable) return;
    const timer = window.setTimeout(() => {
      void onCommand({ type: "SearchProjects", query });
    }, 300);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query, searchable]);
  const textHits =
    searchable && projectSearch?.query === query ? projectSearch.results : null;

  return (
    <WorkspaceShell
      active="home"
      nav={nav}
      title="ホーム"
      description="プロジェクトを作成するか、既存の .vdoc を開きます。"
    >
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

          <div className={ws.cards}>
            <section className={ws.card}>
              <h2 className={ws.cardTitle}>
                <FilePlus size={18} aria-hidden="true" />
                新規プロジェクト
              </h2>
              <p className={ws.cardText}>
                空の .vdoc を作成して、録音や編集を始めます。
              </p>
              <Button
                className={ws.cardAction}
                variant="primary"
                onClick={onNewProject}
              >
                新規作成
              </Button>
            </section>
            <section className={ws.card}>
              <h2 className={ws.cardTitle}>
                <FolderOpen size={18} aria-hidden="true" />
                既存の .vdoc を開く
              </h2>
              <p className={ws.cardText}>
                ローカルまたは共有フォルダから選択します。
              </p>
              <Button className={ws.cardAction} onClick={onOpenProject}>
                ファイルを開く
              </Button>
            </section>
            <section className={ws.card}>
              <h2 className={ws.cardTitle}>
                <AudioLines size={18} aria-hidden="true" />
                音声から新規作成
              </h2>
              <p className={ws.cardText}>
                原本を保持したまま、新規プロジェクトへ取り込みます。
              </p>
              <Button className={ws.cardAction} onClick={onImportAudio}>
                音声を選ぶ
              </Button>
            </section>
          </div>

          <section className={ws.panel} aria-label="最近開いたプロジェクト">
            <div className={ws.panelHead}>
              <h2 className={ws.panelTitle}>最近開いたプロジェクト</h2>
              <span className={ws.spacer} />
              <label className={styles.filter}>
                <Search size={14} aria-hidden="true" />
                <input
                  type="search"
                  placeholder="名前・本文の語で探す"
                  aria-label="プロジェクト名と本文から探す（本文は 2 文字以上）"
                  value={filter}
                  onChange={(e) => setFilter(e.target.value)}
                />
              </label>
              <IconButton
                icon={RotateCw}
                label="状態を調べ直す"
                onClick={() =>
                  void onCommand({ type: "RefreshRecentProjects" })
                }
              />
            </div>
            {recentProjects.length === 0 ? (
              <p className={styles.empty}>
                まだありません。開いたり保存したりしたプロジェクトがここに並びます。
              </p>
            ) : (
              <div className={styles.recent}>
              <table className={styles.table}>
                <thead>
                  <tr>
                    <th scope="col">名前</th>
                    <th scope="col" className={styles.wide}>場所</th>
                    <th scope="col" className={styles.wide}>更新日時</th>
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
                          {/* 幅が狭いときは場所と日時を名前の下にまとめる。 */}
                          <span className={styles.nameMeta}>
                            {row.folder} · {formatDateTime(row.modifiedAt ?? row.openedAt)}
                          </span>
                        </td>
                        <td className={`${styles.folder} ${styles.wide}`} title={row.folder}>
                          {row.folder}
                        </td>
                        <td className={`${styles.date} ${styles.wide}`}>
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
                                  void onCommand({
                                    type: "RefreshRecentProjects",
                                  })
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
              </div>
            )}
            <p className={styles.note}>
              アクセスできない項目はファイルを変更しません。ドライブや共有先を確認してから開き直します。
            </p>
          </section>

          {searchable && (
            <section className={ws.panel} aria-label="本文の検索結果" aria-live="polite">
              <div className={ws.panelHead}>
                <h2 className={ws.panelTitle}>本文に「{query}」を含むプロジェクト</h2>
              </div>
              {textHits === null ? (
                <p className={styles.empty}>探しています…</p>
              ) : textHits.length === 0 ? (
                <p className={styles.empty}>最近開いたプロジェクトの本文には見つかりません。</p>
              ) : (
                <ul className={styles.hits}>
                  {textHits.map((result) => (
                    <li key={result.path} className={styles.hitProject}>
                      <button
                        type="button"
                        className={styles.hitOpen}
                        title={result.path}
                        onClick={() => onOpenRecent(result.path)}
                      >
                        <b>{result.name}</b>
                        <span className={styles.hitCount}>{result.total} 件</span>
                      </button>
                      <ul className={styles.hitLines}>
                        {result.hits.slice(0, 3).map((hit) => (
                          <li key={hit.segmentId}>
                            <span className={styles.hitTime}>{formatSeconds(hit.atSec)}</span>
                            {highlight(hit.snippet, query)}
                          </li>
                        ))}
                      </ul>
                    </li>
                  ))}
                </ul>
              )}
            </section>
          )}

          {project?.path && (
            <ProjectCare
              project={project}
              backups={backups}
              onCommand={onCommand}
            />
          )}
    </WorkspaceShell>
  );
}

/** 秒を「1:02:03」「2:03」にする。 */
function formatSeconds(sec: number): string {
  const total = Math.max(0, Math.floor(sec));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = String(total % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
}

/** 抜粋の中の検索語を強調する。 */
function highlight(snippet: string, query: string) {
  const parts = snippet.split(query);
  return parts.flatMap((part, i) =>
    i === 0 ? [part] : [<mark key={i}>{query}</mark>, part],
  );
}
