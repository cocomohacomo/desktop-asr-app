import {
  FilePen,
  House,
  Keyboard,
  Redo2,
  Search,
  Settings,
  Undo2,
} from "lucide-react";
import { Button } from "./Button.tsx";
import { IconButton } from "./IconButton.tsx";
import { useShortcutHint } from "../app/shortcutHints.tsx";
import styles from "./AppHeader.module.css";

export interface AppHeaderProps {
  projectName: string;
  canUndo: boolean;
  canRedo: boolean;
  undoLabel: string | null;
  redoLabel: string | null;
  saving?: boolean;
  readOnly?: boolean;
  searchOpen?: boolean;
  onOpen: () => void;
  onSave: () => void;
  onSaveAs?: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onGoHome: () => void;
  onToggleSearch: () => void;
  /** 設定のパネルが開いている。 */
  settingsOpen?: boolean;
  onOpenSettings: () => void;
  onToggleShortcuts: () => void;
}

/** Header / App and project（APP-01）: アプリ名・プロジェクト名と、開く・保存・元に戻す・検索・設定。 */
export function AppHeader({
  projectName,
  canUndo,
  canRedo,
  undoLabel,
  redoLabel,
  saving = false,
  readOnly = false,
  searchOpen = false,
  onOpen,
  onSave,
  onSaveAs,
  onUndo,
  onRedo,
  onGoHome,
  onToggleSearch,
  settingsOpen = false,
  onOpenSettings,
  onToggleShortcuts,
}: AppHeaderProps) {
  const saveHint = useShortcutHint("保存", "save");
  return (
    <header className={styles.header}>
      <span className={styles.app}>Desktop ASR</span>
      <h1 className={styles.project} title={projectName}>
        {projectName}
      </h1>
      <div className={styles.actions}>
        <IconButton icon={House} label="ホーム" onClick={onGoHome} />
        <Button disabled={saving} onClick={onOpen}>
          開く
        </Button>
        <Button
          disabled={saving || readOnly}
          title={readOnly ? "読み取り専用のため上書き保存できません" : saveHint}
          onClick={onSave}
        >
          {saving ? "保存中…" : "保存"}
        </Button>
        {onSaveAs && (
          <IconButton
            icon={FilePen}
            label="名前を付けて保存"
            disabled={saving}
            onClick={onSaveAs}
          />
        )}
        <IconButton
          icon={Undo2}
          label={undoLabel ? `元に戻す: ${undoLabel}` : "元に戻す"}
          disabled={!canUndo || saving || readOnly}
          onClick={onUndo}
        />
        <IconButton
          icon={Redo2}
          label={redoLabel ? `やり直し: ${redoLabel}` : "やり直し"}
          disabled={!canRedo || saving || readOnly}
          onClick={onRedo}
        />
        <IconButton
          icon={Search}
          label="プロジェクト内検索・履歴"
          pressed={searchOpen}
          onClick={onToggleSearch}
        />
        <IconButton
          icon={Settings}
          label="設定（認識・話者と辞書・エンジン・表示）"
          pressed={settingsOpen}
          aria-expanded={settingsOpen}
          onClick={onOpenSettings}
        />
        <IconButton
          icon={Keyboard}
          label="キーボードショートカット"
          onClick={onToggleShortcuts}
        />
      </div>
    </header>
  );
}
