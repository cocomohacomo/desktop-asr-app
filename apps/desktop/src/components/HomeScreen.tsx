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
  CircleAlert,
  CircleCheck,
  FilePen,
  FolderOpen,
  Lock,
  RotateCw,
  Search,
  X,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useState } from "react";
import { formatDateTime } from "../app/format.ts";
import { metadataSummary } from "../app/projectMetadata.ts";
import { HomeNewProject, type HomeNewProjectProps } from "./HomeNewProject.tsx";
import { Button } from "./Button.tsx";
import { IconButton } from "./IconButton.tsx";
import { LeftoverBanner } from "./LeftoverBanner.tsx";
import { ProjectCare } from "./ProjectCare.tsx";
import { RecoveryBanner } from "./RecoveryBanner.tsx";
import { StartupStatus } from "./StartupStatus.tsx";
import type { StartupPhase } from "../app/startupPhase.ts";
import styles from "./HomeScreen.module.css";
import ws from "./WorkspaceCards.module.css";
import {
  WorkspaceShell,
  type WorkspaceNavHandlers,
} from "./WorkspaceShell.tsx";
import { tr } from "../i18n.ts";

export interface HomeScreenProps {
  project: ProjectView | null;
  backups: BackupsView | null;
  leftovers: LeftoverView[];
  recoveries: RecoveryView[];
  recentProjects: RecentProjectView[];
  /** 本文の横断検索の結果（SearchProjects の答え）。 */
  projectSearch?: { query: string; results: ProjectSearchResult[] } | null;
  onCommand: (command: Command) => Promise<CommandResult>;
  onOpenProject: () => void;
  onOpenRecent: (path: string) => void;
  /** 新規プロジェクトの 4 つの入口と、選んだファイルの確認。 */
  newProject: Omit<HomeNewProjectProps, "onCommand">;
  /** 編集中のプロジェクト（無ければ null）。未保存なら「未保存・復旧」に出す。 */
  editing: { name: string; dirty: boolean } | null;
  onResumeEditing: () => void;
  onRecoverLeftover: (leftoverId: string) => void;
  onApplyRecovery: (recoveryId: string) => void;
  nav: WorkspaceNavHandlers;
  /** 起動の途中（コアの準備中・音声認識の準備中）。済んだら null。 */
  startup?: StartupPhase | null;
}

const STATE_BADGE: Record<
  RecentProjectView["state"],
  { label: string; icon: LucideIcon; className: string }
> = {
  available: { label: tr("homeScreen.availableLabel"), icon: CircleCheck, className: "badgeOk" },
  readOnly: { label: tr("common.readOnly"), icon: Lock, className: "badgeWarn" },
  unavailable: {
    label: tr("homeScreen.unavailableLabel"),
    icon: CircleAlert,
    className: "badgeError",
  },
};

/**
 * APP-08 Home: 「新規プロジェクト」（録音・ファイル 1 件・複数ファイル・空）と
 * 「プロジェクトを開く」（編集中・復旧・残った保存・最近開いたプロジェクト）。
 * 旧「音声を取り込む」画面はここへ統合した。
 */
export function HomeScreen({
  project,
  backups,
  leftovers,
  recoveries,
  recentProjects,
  projectSearch = null,
  onCommand,
  onOpenProject,
  onOpenRecent,
  newProject,
  editing,
  onResumeEditing,
  onRecoverLeftover,
  onApplyRecovery,
  nav,
  startup = null,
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

  // コアの準備が済むまでは、一覧が空なのか読み込み中なのか分からない。
  const loading = startup === "core";

  return (
    <WorkspaceShell
      active="home"
      nav={nav}
      title={tr("common.home")}
      description={tr("homeScreen.description")}
      actions={<StartupStatus phase={startup} />}
    >
      <HomeNewProject {...newProject} onCommand={onCommand} />

      <section className={styles.group} aria-labelledby="home-open">
        <div className={styles.groupHead}>
          <h2 id="home-open" className={styles.groupTitle}>
            {tr("common.openProject")}
          </h2>
        </div>

        <div className={`${styles.starts} ${styles.opens}`}>
          {editing && (
            <section className={`${ws.card} ${styles.start}`} aria-label={tr("homeScreen.label")}>
              <h3 className={ws.cardTitle}>
                <FilePen size={18} aria-hidden="true" />
                {tr("homeScreen.text")}
              </h3>
              <div className={styles.cardName}>
                {project?.metadata?.title ?? editing.name}
                <span className={`${styles.badge} ${editing.dirty ? styles.badgeWarn : styles.badgeOk}`}>
                  {editing.dirty ? tr("homeScreen.text2") : tr("homeScreen.text3")}
                </span>
              </div>
              <p className={ws.cardMeta}>
                {[
                  project?.metadata?.title ? editing.name : null,
                  project?.path ?? tr("homeScreen.text4"),
                  project?.metadata ? metadataSummary(project.metadata) : null,
                ]
                  .filter(Boolean)
                  .join(" · ")}
              </p>
              <Button className={ws.cardAction} variant="primary" onClick={onResumeEditing}>
                {tr("homeScreen.text5")}
              </Button>
            </section>
          )}
          <section className={`${ws.card} ${styles.start}`} aria-label={tr("homeScreen.label2")}>
            <h3 className={ws.cardTitle}>
              <FolderOpen size={18} aria-hidden="true" />
              {tr("homeScreen.label2")}
            </h3>
            <p className={ws.cardText}>{tr("homeScreen.text6")}</p>
            <Button
              className={ws.cardAction}
              variant={editing ? undefined : "primary"}
              onClick={onOpenProject}
            >
              {tr("homeScreen.text7")}
            </Button>
          </section>
        </div>

        {(recoveries.length > 0 || leftovers.length > 0) && (
        <section className={ws.panel} aria-label={tr("homeScreen.label3")}>
          <div className={ws.panelHead}>
            <h3 className={ws.panelTitle}>{tr("homeScreen.label3")}</h3>
            <span className={styles.count}>{recoveries.length + leftovers.length}</span>
          </div>
          <div className={styles.notices}>
            <RecoveryBanner
              recoveries={recoveries}
              onApply={onApplyRecovery}
              onDefer={(recoveryId) => void onCommand({ type: "DiscardRecoveryLater", recoveryId })}
              onDelete={(recoveryId) => void onCommand({ type: "DeleteRecovery", recoveryId })}
            />
            <LeftoverBanner leftovers={leftovers} onCommand={onCommand} onRecover={onRecoverLeftover} />
          </div>
        </section>
        )}

          <section className={ws.panel} aria-label={tr("homeScreen.label4")}>
            <div className={ws.panelHead}>
              <h2 className={ws.panelTitle}>{tr("homeScreen.label4")}</h2>
              <span className={ws.spacer} />
              <label className={styles.filter}>
                <Search size={14} aria-hidden="true" />
                <input
                  type="search"
                  placeholder={tr("homeScreen.searchPlaceholder")}
                  aria-label={tr("homeScreen.searchLabel")}
                  value={filter}
                  onChange={(e) => setFilter(e.target.value)}
                />
              </label>
              <IconButton
                icon={RotateCw}
                label={tr("homeScreen.label5")}
                onClick={() =>
                  void onCommand({ type: "RefreshRecentProjects" })
                }
              />
            </div>
            {recentProjects.length === 0 ? (
              <p className={styles.empty}>
                {loading
                  ? tr("homeScreen.text8")
                  : tr("homeScreen.text9")}
              </p>
            ) : (
              <div className={styles.recent}>
              <table className={styles.table}>
                <thead>
                  <tr>
                    <th scope="col">{tr("common.name")}</th>
                    <th scope="col" className={`${styles.wide} ${styles.colFolder}`}>{tr("common.location")}</th>
                    <th scope="col" className={`${styles.wide} ${styles.colDate}`}>{tr("common.updatedAt")}</th>
                    <th scope="col" className={styles.colState}>{tr("common.status")}</th>
                    <th scope="col" className={styles.colActions}>{tr("common.actions")}</th>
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
                          {row.path === project?.path && project.metadata?.title && (
                            <span className={styles.rowTitle}>{project.metadata.title}</span>
                          )}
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
                                {tr("common.open")}
                              </Button>
                            )}
                            {row.state === "readOnly" && (
                              <Button onClick={() => onOpenRecent(row.path)}>
                                {tr("homeScreen.text10")}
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
                                {tr("homeScreen.text11")}
                              </Button>
                            )}
                            <IconButton
                              icon={X}
                              label={tr("homeScreen.label6")}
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
                        {tr("homeScreen.text12", { query })}
                      </td>
                    </tr>
                  )}
                </tbody>
              </table>
              </div>
            )}
            <p className={styles.note}>
              {tr("homeScreen.text13")}
            </p>
          </section>

          {searchable && (
            <section className={ws.panel} aria-label={tr("homeScreen.label7")} aria-live="polite">
              <div className={ws.panelHead}>
                <h2 className={ws.panelTitle}>{tr("homeScreen.text14", { query })}</h2>
              </div>
              {textHits === null ? (
                <p className={styles.empty}>{tr("homeScreen.text15")}</p>
              ) : textHits.length === 0 ? (
                <p className={styles.empty}>{tr("homeScreen.text16")}</p>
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
                        <span className={styles.hitCount}>{tr("homeScreen.text17", { total: result.total })}</span>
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

      </section>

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
