import type { CommandResult } from "@desktop-asr/contract";
import {
  ChevronDown,
  ClipboardCopy,
  ClipboardPaste,
  Copy,
  Download,
  FilePen,
  MessageSquareQuote,
  PanelLeftClose,
  PanelLeftOpen,
  Pause,
  Play,
  Save,
  Search,
  Share2,
  Square,
} from "lucide-react";
import { useContext } from "react";
import { resolvedScheme } from "../app/appearance.ts";
import { useShownProgress, type FileProgress } from "../app/fileProgress.ts";
import type { ShortcutAction } from "../app/keyboardShortcuts.ts";
import { ShortcutBindingsContext, useShortcutHint, useShortcutKeys } from "../app/shortcutHints.tsx";
import { getUiPrefs as getPrefs, updateUiPrefs, useUiPrefs } from "../app/uiPrefs.ts";
import { FileProgressLabel } from "./FileProgressLabel.tsx";
import { IconButton } from "./IconButton.tsx";
import { MenuItems, PopoverButton } from "./PopoverButton.tsx";
import { ProjectName } from "./ProjectName.tsx";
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
  /** 左のサイドバーを広げている。 */
  sidebarOpen: boolean;
  onToggleSidebar: () => void;
  /** 録音中なら、その状態（サイドバーを畳んでも隠しても、ここから止められる）。 */
  recording: { paused: boolean; waitingDevice: boolean } | null;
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

/**
 * 編集画面のヘッダー（APP-01 v4.0, 1 行）:
 * サイドバーの開閉 │ 保存・検索・共有 │ ファイル名・保存状態 │ 録音中の表示と停止。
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
  sidebarOpen,
  onToggleSidebar,
  recording,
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
  const sidebarHint = useShortcutHint(
    sidebarOpen ? "サイドバーを畳む" : "サイドバーを広げる",
    "toggleSidebar",
  );
  const stopHint = useShortcutHint("録音を止める", "toggleRecording");
  const pauseHint = useShortcutHint(
    recording?.paused ? "録音を再開する" : "録音を一時停止する",
    "pauseRecording",
  );
  const progress = useShownProgress(fileProgress);
  const { buttonSize } = useUiPrefs();
  const fullName = projectTitle ? `${projectTitle}（${projectName}）` : projectName;
  return (
    <header
      className={styles.header}
      data-command-labels={buttonSize === "small" ? "none" : "row"}
    >
      <IconButton
        icon={sidebarOpen ? PanelLeftClose : PanelLeftOpen}
        label={sidebarHint}
        tip={
          sidebarOpen
            ? "左のコマンドをアイコンだけにして、本文を広くします。"
            : "左のコマンドを、名前つきで出します。"
        }
        aria-expanded={sidebarOpen}
        data-sidebar-toggle=""
        onClick={onToggleSidebar}
      />
      <span className={styles.divider} aria-hidden="true" />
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
      {recording && (
        <div className={styles.recording} role="group" aria-label="録音">
          <span className={styles.recordingState} data-paused={recording.paused || undefined}>
            <span className={styles.dot} aria-hidden="true" />
            <span className={styles.recordingText}>{recording.paused ? "休止中" : "録音中"}</span>
          </span>
          <IconButton
            icon={recording.paused ? Play : Pause}
            label={pauseHint}
            tone="recording"
            disabled={recording.paused && recording.waitingDevice}
            onClick={() => onAction("pauseRecording")}
          />
          <IconButton
            icon={Square}
            label={stopHint}
            tip="録音を終えるかを確かめます。"
            tone="recording"
            onClick={() => onAction("toggleRecording")}
          />
        </div>
      )}
    </header>
  );
}
