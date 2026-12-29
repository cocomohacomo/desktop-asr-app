import type { CommandResult } from "@desktop-asr/contract";
import {
  AudioLines,
  BookA,
  BookOpenCheck,
  ChevronDown,
  ClipboardCopy,
  ClipboardPaste,
  Contact,
  Copy,
  Download,
  Ellipsis,
  FilePen,
  Fingerprint,
  Focus,
  House,
  Info,
  Keyboard,
  MessageSquareQuote,
  Moon,
  NotebookPen,
  PictureInPicture2,
  Redo2,
  Save,
  Search,
  Settings,
  Share2,
  Sun,
  Undo2,
  ZoomIn,
  ZoomOut,
  type LucideIcon,
} from "lucide-react";
import { useContext } from "react";
import { resolvedScheme } from "../app/appearance.ts";
import { commandShown, EDITOR_COMMANDS, type EditorCommand, type EditorCommandId } from "../app/editorCommands.ts";
import { useShownProgress, type FileProgress } from "../app/fileProgress.ts";
import type { ShortcutAction } from "../app/keyboardShortcuts.ts";
import { ShortcutBindingsContext, useShortcutHint, useShortcutKeys, withShortcut } from "../app/shortcutHints.tsx";
import { getUiPrefs as getPrefs, updateUiPrefs, useUiPrefs } from "../app/uiPrefs.ts";
import { FileProgressLabel } from "./FileProgressLabel.tsx";
import { IconButton, type IconButtonProps } from "./IconButton.tsx";
import { MenuItems, PopoverButton, type MenuItem } from "./PopoverButton.tsx";
import { ProjectName } from "./ProjectName.tsx";
import { WindowControls } from "./WindowControls.tsx";
import styles from "./AppHeader.module.css";

export type HeaderSaveState = "saved" | "dirty" | "saving" | "failed";

const SAVE_LABEL: Record<HeaderSaveState, string> = {
  saved: "保存済み",
  dirty: "未保存",
  saving: "保存中",
  failed: "保存に失敗",
};

/** 共有のメニューを開いたときの、本文の選択。 */
export interface ShareTarget {
  /** 本文にカーソルがある。 */
  caret: boolean;
  /** 文字を選んでいる。 */
  ranged: boolean;
}

export interface AppHeaderProps {
  projectName: string;
  /** 試験・開発のときに名前の後ろへ付ける印。 */
  versionNote?: string;
  /** まだ保存していない（ファイルが無い）。 */
  unsaved?: boolean;
  /** ファイル名を変える（読み取り専用なら渡さない）。 */
  onRename?: (name: string) => Promise<CommandResult>;
  /** 増えるたびに名前の欄を開く（ショートカット）。 */
  renameRequest?: number;
  /** 名前の欄を閉じて本文へ戻る。 */
  onRenameDone?: () => void;
  /** メタ情報の題名（ファイル名と違うときに名前の横へ小さく出す）。 */
  projectTitle?: string | null;
  saveState: HeaderSaveState;
  /** 開く・保存の進み具合（長くかかるときだけ、保存状態の所に出す）。 */
  fileProgress?: FileProgress | null;
  saving?: boolean;
  readOnly?: boolean;
  searchOpen?: boolean;
  settingsOpen: boolean;
  /** 録音のミニウィンドウを使えるか。 */
  miniWindow: boolean;
  hasProject: boolean;
  hasContent: boolean;
  canUndo: boolean;
  canRedo: boolean;
  undoLabel: string | null;
  redoLabel: string | null;
  showSpeakers: boolean;
  hasDocument: boolean;
  /** 共有のメニューを開いたときの本文の選択。 */
  shareTarget: ShareTarget;
  /** 共有のメニューを開く直前（本文の選択を覚える）。 */
  onShareOpen: () => void;
  onCopySelection: () => void;
  onPaste: () => void;
  onToggleSearch: () => void;
  /** キーと同じ操作を行う。 */
  onAction: (action: ShortcutAction) => void;
}

/** ライト・ダークを切り替える（OS に合わせていたら、今の逆に固定する。ショートカットからも呼ぶ）。 */
export function toggleThemeMode() {
  updateUiPrefs({ themeMode: resolvedScheme(getPrefs()) === "dark" ? "light" : "dark" });
}

const ICONS: Partial<Record<EditorCommandId, LucideIcon>> = {
  undo: Undo2,
  redo: Redo2,
  home: House,
  projectInfo: Info,
  openMiniWindow: PictureInPicture2,
  nextReview: AudioLines,
  editNote: NotebookPen,
  toggleProofread: BookOpenCheck,
  openDictionaries: BookA,
  openVoiceprints: Fingerprint,
  toggleSpeakerNames: Contact,
  focusMode: Focus,
  zoomIn: ZoomIn,
  zoomOut: ZoomOut,
  shortcutList: Keyboard,
};

/**
 * 編集画面のヘッダー（APP-01 v5.0, 1 行）。ウィンドウのタイトルバーを兼ねる:
 * 保存・検索・共有 │ ファイル名・保存状態 │（つかんで動かせる余白）│ 選んだボタン・…・設定 │ 最小化・最大化・閉じる。
 */
export function AppHeader({
  projectName,
  versionNote = "",
  unsaved = false,
  onRename,
  renameRequest = 0,
  onRenameDone,
  projectTitle = null,
  saveState,
  fileProgress = null,
  saving = false,
  readOnly = false,
  searchOpen = false,
  settingsOpen,
  miniWindow,
  hasProject,
  hasContent,
  canUndo,
  canRedo,
  undoLabel,
  redoLabel,
  showSpeakers,
  hasDocument,
  shareTarget,
  onShareOpen,
  onCopySelection,
  onPaste,
  onToggleSearch,
  onAction,
}: AppHeaderProps) {
  const bindings = useContext(ShortcutBindingsContext);
  const renameKeys = useShortcutKeys("renameProject");
  const searchKeys = useShortcutKeys("findInText", "replaceInText");
  const saveHint = useShortcutHint("上書き保存", "save");
  const progress = useShownProgress(fileProgress);
  const prefs = useUiPrefs();
  const { buttonSize } = prefs;
  const dark = resolvedScheme(prefs) === "dark";
  const fullName = projectTitle ? `${projectTitle}（${projectName}）` : projectName;
  const commands = EDITOR_COMMANDS.filter(
    (c) => c.place === "上部の右" && (c.id !== "openMiniWindow" || miniWindow),
  );
  /** 今の状態で変わる見た目と、押せるか。 */
  const state = ({ id }: EditorCommand): Partial<IconButtonProps> => {
    switch (id) {
      case "undo":
        return {
          disabled: !canUndo || saving || readOnly,
          ...(undoLabel ? { tip: `直前の操作（${undoLabel}）を取り消します。` } : {}),
        };
      case "redo":
        return {
          disabled: !canRedo || saving || readOnly,
          ...(redoLabel ? { tip: `取り消した操作（${redoLabel}）を、もう一度行います。` } : {}),
        };
      case "projectInfo":
        return { disabled: !hasProject };
      case "editNote":
      case "toggleProofread":
        return { disabled: readOnly || !hasContent };
      case "toggleSpeakerNames":
        return { pressed: showSpeakers };
      case "focusMode":
        return { pressed: prefs.focusMode };
      case "toggleTheme":
        return { icon: dark ? Sun : Moon, text: dark ? "ライトの画面にする" : "ダークの画面にする" };
      default:
        return {};
    }
  };
  const menuItems = commands
    .filter((c) => c.menu)
    .sort((x, y) => (x.menu ?? 0) - (y.menu ?? 0))
    .map((command, i, all): MenuItem => {
      const now = state(command);
      const action = command.id as ShortcutAction;
      return {
        key: command.id,
        icon: now.icon ?? ICONS[command.id],
        label: now.text ?? command.text,
        checked: now.pressed,
        hint: bindings[action][0],
        disabled: now.disabled,
        divided: i > 0 && all[i - 1]!.menu !== command.menu,
        stay: action === "zoomIn" || action === "zoomOut",
        onSelect: () => onAction(action),
      };
    });
  return (
    <header
      data-titlebar=""
      className={styles.header}
      data-command-labels={buttonSize === "small" ? "none" : "row"}
    >
      <div className={styles.actions}>
        <span className={styles.split} role="group" aria-label="保存">
          <IconButton
            icon={Save}
            text="保存"
            label={saving ? "保存中…" : saveHint}
            tip={
              readOnly
                ? "この文書は読み取り専用なので、上書きできません。右の ▾ の「名前を付けて保存」なら保存できます。"
                : "音声と文字起こしを、1 つのファイル（.vdoc）に保存します。"
            }
            disabled={saving || readOnly}
            onClick={() => onAction("save")}
          />
          <PopoverButton
            icon={ChevronDown}
            size={12}
            className={styles.more}
            label="保存のしかたを選ぶ"
            disabled={saving}
          >
            {(close) => (
              <MenuItems
                close={close}
                items={[
                  {
                    key: "save",
                    icon: Save,
                    label: "上書き保存",
                    note: readOnly ? "読み取り専用なので、上書きできません" : "今のファイルに保存します",
                    hint: bindings.save[0],
                    disabled: readOnly,
                    onSelect: () => onAction("save"),
                  },
                  {
                    key: "saveAs",
                    icon: FilePen,
                    label: "名前を付けて保存…",
                    note: "別の名前や場所に、新しいファイルとして保存します",
                    hint: bindings.saveAs[0],
                    onSelect: () => onAction("saveAs"),
                  },
                ]}
              />
            )}
          </PopoverButton>
        </span>
        <IconButton
          icon={Search}
          text="検索"
          label={`検索と置換${searchKeys}`}
          tip="本文から言葉を探したり、まとめて置き換えたりします。"
          pressed={searchOpen}
          aria-expanded={searchOpen}
          onClick={onToggleSearch}
        />
        <PopoverButton
          icon={Share2}
          text="共有"
          label="共有（書き出し・コピー・貼り付け）"
          tip="ファイルにしたり、コピーしてメールや Word に貼り付けたりします。インターネットには送りません。"
          disabled={!hasDocument}
          onOpen={onShareOpen}
        >
          {(close) => (
            <MenuItems
              close={close}
              items={[
                {
                  key: "export",
                  icon: Download,
                  label: "ダウンロード（書き出し）…",
                  note: "Word・テキスト・字幕・CSV・音声ファイルにします",
                  hint: bindings.exportText[0],
                  onSelect: () => onAction("exportText"),
                },
                {
                  key: "copyAll",
                  icon: ClipboardCopy,
                  label: "全文をコピー",
                  note: "メールや Word に貼り付けられます",
                  hint: bindings.copyAll[0],
                  onSelect: () => onAction("copyAll"),
                },
                {
                  key: "copySpeakers",
                  icon: MessageSquareQuote,
                  label: "この段落を話者つきでコピー",
                  note: "発話を選んでいれば、選んだ発話をコピーします",
                  hint: bindings.copyWithSpeakers[0],
                  disabled: !shareTarget.caret,
                  onSelect: () => onAction("copyWithSpeakers"),
                },
                {
                  key: "copy",
                  icon: Copy,
                  label: "選んだ文字をコピー",
                  hint: "Ctrl+C",
                  disabled: !shareTarget.ranged,
                  onSelect: onCopySelection,
                },
                {
                  key: "paste",
                  icon: ClipboardPaste,
                  label: "カーソルの位置に貼り付け",
                  hint: "Ctrl+V",
                  disabled: !shareTarget.caret || readOnly || saving,
                  onSelect: onPaste,
                },
              ]}
            />
          )}
        </PopoverButton>
      </div>
      <span className={styles.divider} aria-hidden="true" />
      <div className={styles.title}>
        <h1 className={styles.project}>
          {onRename ? (
            <ProjectName
              name={projectName}
              unsaved={unsaved}
              hint={`${fullName}\n${
                unsaved ? "押すと、保存するときの名前を付けられます。" : "押すと、ファイル名を変えられます。"
              }${renameKeys}`}
              request={renameRequest}
              onRename={onRename}
              onDone={() => onRenameDone?.()}
            />
          ) : (
            <span className={styles.name} title={fullName}>
              {projectName}
            </span>
          )}
          {versionNote}
        </h1>
        {projectTitle && (
          <span className={styles.projectTitle} title={projectTitle}>
            {projectTitle}
          </span>
        )}
        <span className={`${styles.save} ${styles[saveState] ?? ""}`} role="status">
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
      <div className={styles.pinned} data-command-labels="none">
        {commands
          .filter((c) => commandShown(prefs.commands, c.id))
          .map((command) => {
            const now = state(command);
            const action = command.id as ShortcutAction;
            return (
              <IconButton
                key={command.id}
                icon={ICONS[command.id] ?? Info}
                tip={command.tip}
                {...now}
                text={undefined}
                label={withShortcut(now.text ?? command.text, bindings, action)}
                onClick={() => onAction(action)}
              />
            );
          })}
      </div>
      <PopoverButton icon={Ellipsis} label="そのほかの操作">
        {(close) => <MenuItems close={close} items={menuItems} />}
      </PopoverButton>
      <IconButton
        icon={Settings}
        label={withShortcut("設定", bindings, "openSettings")}
        tip="文字起こし・話者・辞書・表示・キーなどを、使いやすいように変えます。"
        pressed={settingsOpen}
        aria-expanded={settingsOpen}
        onClick={() => onAction("openSettings")}
      />
      <WindowControls />
    </header>
  );
}
