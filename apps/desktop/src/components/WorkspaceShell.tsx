import {
  BookText,
  FilePen,
  House,
  Layers,
  Settings,
  Users,
  type LucideIcon,
} from "lucide-react";
import type { ReactNode } from "react";
import { useShownProgress, type FileProgress } from "../app/fileProgress.ts";
import { FileProgressLabel } from "./FileProgressLabel.tsx";
import { WindowControls } from "./WindowControls.tsx";
import styles from "./WorkspaceShell.module.css";
import { tr } from "../i18n.ts";

export type WorkspacePage =
  | "home"
  | "batch"
  | "voiceprints"
  | "dictionaries"
  | "settings";

/** 左のワークスペースナビの遷移先。APP-08〜14 で共通。 */
export interface WorkspaceNavHandlers {
  onHome: () => void;
  onBatch: () => void;
  onLibrary: (tab: "voiceprints" | "dictionaries" | "settings") => void;
  /** 編集中のファイルがあるときだけ。無いときは「編集中」の欄を出さない。 */
  onBack?: () => void;
  /** 編集中のファイル名（「編集中」の欄に出す）。 */
  editingName?: string;
  /** 開く・保存の進み具合（長くかかるときだけ上の帯に出す）。 */
  fileProgress?: FileProgress | null;
  /** 予約している録音の表示。 */
  reservation?: ReactNode;
}

function NavItem({
  icon: Icon,
  label,
  active,
  disabled = false,
  title,
  onClick,
}: {
  icon: LucideIcon;
  label: string;
  active: boolean;
  disabled?: boolean;
  title?: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      className={[styles.navItem, active ? styles.navActive : ""].join(" ")}
      aria-current={active ? "page" : undefined}
      disabled={disabled}
      title={title ?? label}
      onClick={active ? undefined : onClick}
    >
      <Icon size={16} aria-hidden="true" />
      <span className={styles.navLabel}>{label}</span>
    </button>
  );
}

export interface WorkspaceShellProps {
  active: WorkspacePage;
  nav: WorkspaceNavHandlers;
  title: string;
  description: string;
  actions?: ReactNode;
  children: ReactNode;
}

/** APP-08〜14 の補助画面の枠: 上の帯・ワークスペースナビ・ページ見出し。 */
export function WorkspaceShell({
  active,
  nav,
  title,
  description,
  actions,
  children,
}: WorkspaceShellProps) {
  const progress = useShownProgress(nav.fileProgress ?? null);
  return (
    <div className={styles.shell}>
      <header className={styles.topbar} data-titlebar="">
        <span className={styles.app}>VDoc Studio</span>
        <span className={styles.crumb}>{tr("workspaceShell.text")}</span>
        {progress && (
          <>
            <span className={styles.fileName} title={progress.name}>
              {progress.name}
            </span>
            <FileProgressLabel progress={progress} />
          </>
        )}
        {nav.reservation && <span className={styles.reservation}>{nav.reservation}</span>}
        <WindowControls />
      </header>
      <div className={styles.body}>
        <nav className={styles.nav} aria-label={tr("workspaceShell.text")}>
          {nav.onBack && (
            <>
              <p className={styles.navHeading}>{tr("workspaceShell.text2")}</p>
              <button
                type="button"
                className={[styles.navItem, styles.editing].join(" ")}
                title={tr("common.backToEditor")}
                aria-label={tr("workspaceShell.buttonLabel", { editingName: nav.editingName ?? tr("common.untitled") })}
                onClick={nav.onBack}
              >
                <FilePen size={16} aria-hidden="true" />
                <span className={styles.editingName}>{nav.editingName ?? tr("common.untitled")}</span>
              </button>
              <span className={styles.navGap} aria-hidden="true" />
            </>
          )}
          <p className={styles.navHeading}>{tr("workspaceShell.text")}</p>
          <NavItem
            icon={House}
            label={tr("common.home")}
            active={active === "home"}
            onClick={nav.onHome}
          />
          <NavItem
            icon={Layers}
            label={tr("common.batch")}
            active={active === "batch"}
            onClick={nav.onBatch}
          />
          <NavItem
            icon={Users}
            label={tr("common.speakerLibrary")}
            active={active === "voiceprints"}
            onClick={() => nav.onLibrary("voiceprints")}
          />
          <NavItem
            icon={BookText}
            label={tr("common.dictionaryLibrary")}
            active={active === "dictionaries"}
            onClick={() => nav.onLibrary("dictionaries")}
          />
          <NavItem
            icon={Settings}
            label={tr("common.settings")}
            active={active === "settings"}
            onClick={() => nav.onLibrary("settings")}
          />
        </nav>

        <main className={styles.page}>
          <div className={styles.pageHead}>
            <div>
              <h1 className={styles.title}>{title}</h1>
              <p className={styles.lead}>{description}</p>
            </div>
            {actions && <div className={styles.headActions}>{actions}</div>}
          </div>
          {children}
        </main>
      </div>
    </div>
  );
}
