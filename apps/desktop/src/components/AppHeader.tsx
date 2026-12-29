import type { CommandResult } from "@desktop-asr/contract";
import type { ReactNode, WheelEvent } from "react";
import {
  ClipboardCopy,
  Download,
  Ellipsis,
  Focus,
  House,
  FilePen,
  Info,
  Keyboard,
  Moon,
  PictureInPicture2,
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
import { MenuItems, PopoverButton, type MenuItem } from "./PopoverButton.tsx";
import { ProjectName } from "./ProjectName.tsx";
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
  /** 録音のミニウィンドウを開く（使えなければ出さない。幅が足りないとき「その他」に出す）。 */
  onOpenMiniWindow?: () => void;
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
  versionNote = "",
  unsaved = false,
  onRename,
  renameRequest = 0,
  onRenameDone,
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
  onOpenMiniWindow,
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
  const { ref: headerRef, more } = useHeaderLabels();
  const renameKeys = useShortcutKeys("renameProject");
  const progress = useShownProgress(fileProgress);
  const prefs = useUiPrefs();
  const dark = resolvedScheme(prefs) === "dark";
  const copyHint = useShortcutHint("全文をコピー", "copyAll");
  const focusHint = useShortcutHint(prefs.focusMode ? "集中モードを終える" : "集中モード", "focusMode");
  const themeHint = useShortcutHint(dark ? "明るい画面にする" : "暗い画面にする", "toggleTheme");
  const saveHint = useShortcutHint("保存", "save");
  const homeHint = useShortcutHint("ホームへ戻る", "home");
  const undoHint = useShortcutHint("元に戻す", "undo");
  const saveAsHint = useShortcutHint("名前を付けて保存", "saveAs");
  const exportHint = useShortcutHint("書き出し", "exportText");
  const infoHint = useShortcutHint("この文書の情報", "projectInfo");
  const searchKeys = useShortcutKeys("findInText", "replaceInText");
  const listHint = useShortcutHint("キーボード操作の一覧", "shortcutList");
  const settingsHint = useShortcutHint("設定", "openSettings");
  const redoHint = useShortcutHint("やり直し", "redo");
  const miniHint = useShortcutHint("録音のミニウィンドウを開く", "openMiniWindow");

  /** 幅が足りないとき「その他」へ移す操作（`more` が小さいものから移す）。 */
  const extras = [
    {
      more: 1,
      icon: Focus,
      text: "集中",
      label: focusHint,
      tip: prefs.focusMode ? "タイムラインを元のように表示します。" : "タイムラインを隠して、本文だけを大きく表示します。",
      pressed: prefs.focusMode,
      onClick: () => updateUiPrefs({ focusMode: !prefs.focusMode }),
    },
    {
      more: 1,
      icon: dark ? Sun : Moon,
      text: dark ? "ライト" : "ダーク",
      label: themeHint,
      tip: "画面の明るさを切り替えます。色合いは設定の「表示」で選べます。",
      onClick: toggleThemeMode,
    },
    {
      more: 1,
      icon: Keyboard,
      text: "キー",
      label: listHint,
      tip: "使えるキーボードのショートカットを一覧で見ます。",
      onClick: onToggleShortcuts,
    },
  ];
  const fileExtras = [
    ...(onSaveAs
      ? [
          {
            more: 2,
            icon: FilePen,
            text: "別名保存",
            label: saveAsHint,
            tip: "別の名前や別の場所に、新しいファイルとして保存します。",
            disabled: saving,
            onClick: onSaveAs,
          },
        ]
      : []),
    ...(onCopyAll
      ? [
          {
            more: 2,
            icon: ClipboardCopy,
            text: "全文コピー",
            label: copyHint,
            tip: "文字起こしの全文をコピーして、メールや Word に貼り付けられるようにします。",
            onClick: onCopyAll,
          },
        ]
      : []),
  ];
  const info = onShowInfo && {
    more: 3,
    icon: Info,
    text: "情報",
    label: infoHint,
    tip: "題名・日時・場所・参加者などを見たり、書き込んだりします。",
    onClick: onShowInfo,
  };
  const mini = onOpenMiniWindow && {
    more: 3,
    icon: PictureInPicture2,
    label: miniHint,
    tip: "ほかのアプリの手前に、録音時間と文字を見せる小さな窓を出します。",
    onClick: onOpenMiniWindow,
  };
  const moved: MenuItem[] = [info, mini, ...fileExtras, ...extras]
    .filter((item) => item !== undefined)
    .filter((item) => item.more <= more)
    .map((item) => ({
      key: item.label,
      label: item.label,
      note: item.tip,
      icon: item.icon,
      disabled: "disabled" in item && item.disabled === true,
      onSelect: item.onClick,
    }));
  const fullName = projectTitle ? `${projectTitle}（${projectName}）` : projectName;
  const extraButton = ({ more: level, ...item }: (typeof extras)[number]) => (
    <IconButton key={item.label} data-more={level} {...item} />
  );
  return (
    <header ref={headerRef} className={styles.header}>
      <IconButton
        icon={House}
        text="ホーム"
        label={homeHint}
        tip="最近の文書や、新しく作る画面に移ります。今の文書は開いたままです。"
        onClick={onGoHome}
      />
      <span className={styles.divider} aria-hidden="true" />
      {/* 案件名・保存状態・録音と再生の操作。入りきらないときは横にスクロールする（ホイールでも動く）。 */}
      <div className={styles.scroller} data-header-scroller="" onWheel={scrollSideways}>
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
            <span title={fullName}>{projectName}</span>
          )}
          {versionNote}
        </h1>
        {projectTitle && (
          <span className={styles.projectTitle} title={projectTitle}>
            {projectTitle}
          </span>
        )}
        {info && extraButton(info)}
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
          tip={undoLabel ? `直前の操作（${undoLabel}）を取り消します。` : "直前の操作を取り消します。今は取り消す操作がありません。"}
          disabled={!canUndo || saving || readOnly}
          onClick={onUndo}
        />
        <IconButton
          icon={Redo2}
          text="やり直し"
          label={redoHint}
          tip={redoLabel ? `取り消した操作（${redoLabel}）を、もう一度行います。` : "「元に戻す」で取り消した操作を、もう一度行います。"}
          disabled={!canRedo || saving || readOnly}
          onClick={onRedo}
        />
        <span className={styles.divider} aria-hidden="true" />
        <IconButton
          icon={Save}
          text="保存"
          label={saving ? "保存中…" : saveHint}
          tip={
            readOnly
              ? "この文書は読み取り専用なので、上書きできません。「名前を付けて保存」なら保存できます。"
              : "音声と文字起こしを、1 つのファイル（.vdoc）に保存します。"
          }
          disabled={saving || readOnly}
          onClick={onSave}
        />
        {onExport && (
          <IconButton
            icon={Download}
            text="書き出し"
            label={exportHint}
            tip="テキスト・字幕・Word・CSV や音声ファイルにして、ほかのアプリで使えるようにします。"
            onClick={onExport}
          />
        )}
        {fileExtras.map(extraButton)}
        <IconButton
          icon={Search}
          text="検索"
          label={`検索と置換${searchKeys}`}
          tip="本文から言葉を探したり、まとめて置き換えたりします。"
          pressed={searchOpen}
          aria-expanded={searchOpen}
          onClick={onToggleSearch}
        />
        {extras.map(extraButton)}
        {moved.length > 0 && (
          <PopoverButton
            icon={Ellipsis}
            text="その他"
            label="その他の操作"
            tip="画面の幅に入りきらない操作を、ここにまとめています。"
          >
            {(close) => <MenuItems items={moved} close={close} />}
          </PopoverButton>
        )}
        <IconButton
          icon={Settings}
          text="設定"
          label={settingsHint}
          tip="文字起こし・話者・辞書・表示・キーなどを、使いやすいように変えます。"
          pressed={settingsOpen}
          aria-expanded={settingsOpen}
          onClick={onOpenSettings}
        />
      </div>
    </header>
  );
}
