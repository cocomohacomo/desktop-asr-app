import {
  ArrowLeft,
  BookText,
  FileAudio,
  House,
  Layers,
  Search,
  Settings,
  Users,
  type LucideIcon,
} from "lucide-react";
import type { ReactNode } from "react";
import styles from "./WorkspaceShell.module.css";

export type WorkspacePage =
  | "home"
  | "import"
  | "batch"
  | "voiceprints"
  | "dictionaries"
  | "settings";

/** 左のワークスペースナビの遷移先。APP-08〜14 で共通。 */
export interface WorkspaceNavHandlers {
  onHome: () => void;
  onImportAudio: () => void;
  onBatch: () => void;
  onSearch: () => void;
  onLibrary: (tab: "voiceprints" | "dictionaries" | "settings") => void;
  /** プロジェクトが開かれていないときは検索・履歴を無効にする。 */
  searchDisabled: boolean;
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
      title={title}
      onClick={active ? undefined : onClick}
    >
      <Icon size={16} aria-hidden="true" />
      {label}
    </button>
  );
}

export interface WorkspaceShellProps {
  active: WorkspacePage;
  nav: WorkspaceNavHandlers;
  /** ページ見出し上の範囲表示（例: アプリ共通ライブラリ）。 */
  scope?: string;
  title: string;
  description: string;
  actions?: ReactNode;
  /** 編集画面へ戻る。文書名は出さず、ナビ見出しの上に中央揃えで置く。 */
  onBack?: () => void;
  children: ReactNode;
}

/** APP-08〜14 の補助画面の枠: 上の帯・ワークスペースナビ・ページ見出し。 */
export function WorkspaceShell({
  active,
  nav,
  scope,
  title,
  description,
  actions,
  onBack,
  children,
}: WorkspaceShellProps) {
  return (
    <div className={styles.shell}>
      <header className={styles.topbar}>
        <span className={styles.app}>Desktop ASR</span>
        <span className={styles.crumb}>ワークスペース</span>
      </header>
      <div className={styles.body}>
        <nav className={styles.nav} aria-label="ワークスペース">
          {onBack && (
            <button
              type="button"
              className={styles.back}
              onClick={onBack}
            >
              <ArrowLeft size={16} aria-hidden="true" />
              編集ファイルに戻る
            </button>
          )}
          <p className={styles.navHeading}>ワークスペース</p>
          <NavItem
            icon={House}
            label="ホーム"
            active={active === "home"}
            onClick={nav.onHome}
          />
          <NavItem
            icon={FileAudio}
            label="音声を取り込む"
            active={active === "import"}
            onClick={nav.onImportAudio}
          />
          <NavItem
            icon={Layers}
            label="バッチ処理"
            active={active === "batch"}
            onClick={nav.onBatch}
          />
          <NavItem
            icon={Search}
            label="検索・履歴"
            active={false}
            disabled={nav.searchDisabled}
            title={
              nav.searchDisabled ? "プロジェクトを開くと使えます" : undefined
            }
            onClick={nav.onSearch}
          />
          <NavItem
            icon={Users}
            label="話者ライブラリ"
            active={active === "voiceprints"}
            onClick={() => nav.onLibrary("voiceprints")}
          />
          <NavItem
            icon={BookText}
            label="辞書ライブラリ"
            active={active === "dictionaries"}
            onClick={() => nav.onLibrary("dictionaries")}
          />
          <NavItem
            icon={Settings}
            label="設定"
            active={active === "settings"}
            onClick={() => nav.onLibrary("settings")}
          />
        </nav>

        <main className={styles.page}>
          <div className={styles.pageHead}>
            <div>
              {scope && <span className={styles.scope}>{scope}</span>}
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
