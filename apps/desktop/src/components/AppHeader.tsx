import type { ReactNode, WheelEvent } from "react";
import {
  Download,
  House,
  FilePen,
  Keyboard,
  Redo2,
  Save,
  Search,
  Settings,
  Undo2,
} from "lucide-react";
import { IconButton } from "./IconButton.tsx";
import { useShortcutHint } from "../app/shortcutHints.tsx";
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
  saveState: HeaderSaveState;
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
}

/**
 * 編集画面のヘッダー（APP-01 v3.0, 1 行）:
 * ワークスペース │ 案件名・保存状態 │ 録音・文字起こし・再生 │ 元に戻す・やり直し │ 保存・検索・設定。
 */
export function AppHeader({
  projectName,
  saveState,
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
}: AppHeaderProps) {
  const saveHint = useShortcutHint("保存", "save");
  const homeHint = useShortcutHint("ワークスペース", "home");
  const undoHint = useShortcutHint(
    undoLabel ? `元に戻す: ${undoLabel}` : "元に戻す",
    "undo",
  );
  const redoHint = useShortcutHint(
    redoLabel ? `やり直し: ${redoLabel}` : "やり直し",
    "redo",
  );
  return (
    <header className={styles.header}>
      <IconButton icon={House} label={homeHint} onClick={onGoHome} />
      <span className={styles.divider} aria-hidden="true" />
      {/* 案件名・保存状態・録音と再生の操作。入りきらないときは横にスクロールする（ホイールでも動く）。 */}
      <div className={styles.scroller} onWheel={scrollSideways}>
      <div className={styles.title}>
        <h1 className={styles.project} title={projectName}>
          {projectName}
        </h1>
        <span
          className={`${styles.save} ${styles[saveState] ?? ""}`}
          role="status"
        >
          <span className={styles.dot} aria-hidden="true" />
          {SAVE_LABEL[saveState]}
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
          label={undoHint}
          disabled={!canUndo || saving || readOnly}
          onClick={onUndo}
        />
        <IconButton
          icon={Redo2}
          label={redoHint}
          disabled={!canRedo || saving || readOnly}
          onClick={onRedo}
        />
        <span className={styles.divider} aria-hidden="true" />
        <IconButton
          icon={Save}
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
            label="名前を付けて保存"
            disabled={saving}
            onClick={onSaveAs}
          />
        )}
        {onExport && (
          <IconButton
            icon={Download}
            label="書き出し（テキスト・字幕・Word・CSV）"
            onClick={onExport}
          />
        )}
        <IconButton
          icon={Search}
          label="本文内を検索（Ctrl+F）"
          pressed={searchOpen}
          aria-expanded={searchOpen}
          onClick={onToggleSearch}
        />
        <IconButton
          icon={Keyboard}
          label="キーボードショートカット"
          onClick={onToggleShortcuts}
        />
        <IconButton
          icon={Settings}
          label="設定（認識・話者と辞書・エンジン・表示）"
          pressed={settingsOpen}
          aria-expanded={settingsOpen}
          onClick={onOpenSettings}
        />
      </div>
    </header>
  );
}
