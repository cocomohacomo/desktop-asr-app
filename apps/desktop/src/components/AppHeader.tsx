import type { ReactNode, WheelEvent } from "react";
import {
  ClipboardCopy,
  Download,
  Focus,
  House,
  FilePen,
  Info,
  Keyboard,
  Moon,
  Redo2,
  Save,
  Search,
  Settings,
  Sun,
  Undo2,
} from "lucide-react";
import { resolvedScheme } from "../app/appearance.ts";
import { getUiPrefs as getPrefs, updateUiPrefs, useUiPrefs } from "../app/uiPrefs.ts";
import { useShownProgress, type FileProgress } from "../app/fileProgress.ts";
import { useHeaderLabels } from "../app/useHeaderLabels.ts";
import { FileProgressLabel } from "./FileProgressLabel.tsx";
import { IconButton } from "./IconButton.tsx";
import { useShortcutHint, useShortcutKeys } from "../app/shortcutHints.tsx";
import styles from "./AppHeader.module.css";

/** 縦のホイールを、横にスクロールできる欄の横スクロールに回す。 */
function scrollSideways(event: WheelEvent<HTMLDivElement>) {
  const el = event.currentTarget;
  if (el.scrollWidth <= el.clientWidth || event.deltaX !== 0) return;
  el.scrollLeft += event.deltaY;
}

export type HeaderSaveState = "saved" | "dirty" | "saving" | "failed";

const SAVE_LABEL: Record<HeaderSaveState, string> = {
  saved: "保存済み",
  dirty: "未保存",
  saving: "保存中",
  failed: "保存に失敗",
};

export interface AppHeaderProps {
  projectName: string;
  /** メタ情報の題名（ファイル名と違うときに名前の横へ小さく出す）。 */
  projectTitle?: string | null;
  /** プロジェクト情報（メタ情報）を開く。 */
  onShowInfo?: () => void;
  saveState: HeaderSaveState;
  /** 開く・保存の進み具合（長くかかるときだけ、保存状態の所に出す）。 */
  fileProgress?: FileProgress | null;
  canUndo: boolean;
  canRedo: boolean;
  undoLabel: string | null;
  redoLabel: string | null;
  saving?: boolean;
  readOnly?: boolean;
  searchOpen?: boolean;
  /** 録音・文字起こし・再生（ヘッダーの中央）。 */
  controls?: ReactNode;
  onSave: () => void;
  onSaveAs?: () => void;
  /** 文字起こしを書き出す（テキスト・字幕・Word・CSV）。 */
  onExport?: () => void;
  onUndo: () => void;
  onRedo: () => void;
  /** ワークスペース（ホーム・取り込み・ライブラリ）へ。 */
  onGoHome: () => void;
  onToggleSearch: () => void;
  /** 設定のパネルが開いている。 */
  settingsOpen?: boolean;
  onOpenSettings: () => void;
  onToggleShortcuts: () => void;
  /** 全文をコピー（内容は設定 › コピーと書き出し）。 */
  onCopyAll?: () => void;
}

/** ライト・ダークを切り替える（OS に合わせていたら、今の逆に固定する。ショートカットからも呼ぶ）。 */
export function toggleThemeMode() {
  updateUiPrefs({ themeMode: resolvedScheme(getPrefs()) === "dark" ? "light" : "dark" });
}

/**
 * 編集画面のヘッダー（APP-01 v3.0, 1 行）:
 * ワークスペース │ 案件名・保存状態 │ 録音・文字起こし・再生 │ 元に戻す・やり直し │ 保存・検索・設定。
 */
export function AppHeader({
  projectName,
  projectTitle = null,
  onShowInfo,
  saveState,
  fileProgress = null,
  canUndo,
  canRedo,
  undoLabel,
  redoLabel,
  saving = false,
  readOnly = false,
  searchOpen = false,
  controls,
  onSave,
  onSaveAs,
  onExport,
  onUndo,
  onRedo,
  onGoHome,
  onToggleSearch,
  settingsOpen = false,
  onOpenSettings,
  onToggleShortcuts,
  onCopyAll,
}: AppHeaderProps) {
  const headerRef = useHeaderLabels();
  const progress = useShownProgress(fileProgress);
  const prefs = useUiPrefs();
  const dark = resolvedScheme(prefs) === "dark";
  const copyHint = useShortcutHint("全文をコピー（内容は設定 › コピーと書き出し）", "copyAll");
  const focusHint = useShortcutHint(
    prefs.focusMode ? "集中モードを終える" : "集中モード（本文だけにする）",
    "focusMode",
  );
  const themeHint = useShortcutHint(dark ? "ライトにする" : "ダークにする", "toggleTheme");
  const saveHint = useShortcutHint("保存", "save");
  const homeHint = useShortcutHint("ワークスペース", "home");
  const undoHint = useShortcutHint(
    undoLabel ? `元に戻す: ${undoLabel}` : "元に戻す",
    "undo",
  );
  const saveAsHint = useShortcutHint("名前を付けて保存", "saveAs");
  const exportHint = useShortcutHint("書き出し（テキスト・字幕・Word・CSV）", "exportText");
  const infoHint = useShortcutHint("プロジェクト情報（題名・作成者・タグなど）", "projectInfo");
  const searchKeys = useShortcutKeys("findInText", "replaceInText");
  const listHint = useShortcutHint("キーボードショートカット", "shortcutList");
  const settingsHint = useShortcutHint("設定（認識・話者と辞書・エンジン・表示）", "openSettings");
  const redoHint = useShortcutHint(
    redoLabel ? `やり直し: ${redoLabel}` : "やり直し",
    "redo",
  );
  return (
    <header ref={headerRef} className={styles.header}>
      <IconButton icon={House}
          text="ホーム" main label={homeHint} onClick={onGoHome} />
      <span className={styles.divider} aria-hidden="true" />
      {/* 案件名・保存状態・録音と再生の操作。入りきらないときは横にスクロールする（ホイールでも動く）。 */}
      <div className={styles.scroller} data-header-scroller="" onWheel={scrollSideways}>
      <div className={styles.title}>
        <h1 className={styles.project} title={projectTitle ? `${projectTitle}（${projectName}）` : projectName}>
          {projectName}
        </h1>
        {projectTitle && (
          <span className={styles.projectTitle} title={projectTitle}>
            {projectTitle}
          </span>
        )}
        {onShowInfo && (
          <IconButton icon={Info}
          text="情報" label={infoHint} onClick={onShowInfo} />
        )}
        <span
          className={`${styles.save} ${styles[saveState] ?? ""}`}
          role="status"
        >
          {progress ? (
            <FileProgressLabel progress={progress} />
          ) : (
            <>
              <span className={styles.dot} aria-hidden="true" />
              {SAVE_LABEL[saveState]}
            </>
          )}
        </span>
      </div>
      {controls && (
        <>
          <span className={styles.divider} aria-hidden="true" />
          <div className={styles.controls}>{controls}</div>
        </>
      )}
      </div>
      <div className={styles.actions}>
        <IconButton
          icon={Undo2}
          text="元に戻す"
          label={undoHint}
          disabled={!canUndo || saving || readOnly}
          onClick={onUndo}
        />
        <IconButton
          icon={Redo2}
          text="やり直し"
          label={redoHint}
          disabled={!canRedo || saving || readOnly}
          onClick={onRedo}
        />
        <span className={styles.divider} aria-hidden="true" />
        <IconButton
          icon={Save}
          text="保存" main
          label={
            readOnly
              ? "読み取り専用のため上書き保存できません"
              : saving
                ? "保存中…"
                : saveHint
          }
          disabled={saving || readOnly}
          onClick={onSave}
        />
        {onSaveAs && (
          <IconButton
            icon={FilePen}
          text="別名保存"
            label={saveAsHint}
            disabled={saving}
            onClick={onSaveAs}
          />
        )}
        {onExport && (
          <IconButton
            icon={Download}
          text="書き出し" main
            label={exportHint}
            onClick={onExport}
          />
        )}
        {onCopyAll && (
          <IconButton
            icon={ClipboardCopy}
          text="全文コピー"
            label={copyHint}
            onClick={onCopyAll}
          />
        )}
        <IconButton
          icon={Search}
          text="検索" main
          label={`本文内を検索・置換${searchKeys}`}
          pressed={searchOpen}
          aria-expanded={searchOpen}
          onClick={onToggleSearch}
        />
        <IconButton
          icon={Focus}
          text="集中"
          label={focusHint}
          pressed={prefs.focusMode}
          onClick={() => updateUiPrefs({ focusMode: !prefs.focusMode })}
        />
        <IconButton
          icon={dark ? Sun : Moon}
          text={dark ? "ライト" : "ダーク"}
          label={themeHint}
          onClick={toggleThemeMode}
        />
        <IconButton
          icon={Keyboard}
          text="キー"
          label={listHint}
          onClick={onToggleShortcuts}
        />
        <IconButton
          icon={Settings}
          text="設定" main
          label={settingsHint}
          pressed={settingsOpen}
          aria-expanded={settingsOpen}
          onClick={onOpenSettings}
        />
      </div>
    </header>
  );
}
