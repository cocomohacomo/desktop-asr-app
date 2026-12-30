import type { CommandResult } from "@desktop-asr/contract";
import { ChevronDown, Ellipsis, FilePen, Plus, Save } from "lucide-react";
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { MENU_COMMANDS, QUICK_PLACES, type MenuCommandId } from "../app/editorCommands.ts";
import { useShownProgress, type FileProgress } from "../app/fileProgress.ts";
import type { Bindings, ShortcutAction } from "../app/keyboardShortcuts.ts";
import { dropOrder, fitQuickMenu } from "../app/quickMenuFit.ts";
import { useShortcutKeys } from "../app/shortcutHints.tsx";
import { useUiPrefs } from "../app/uiPrefs.ts";
import { QuickAdd } from "./AddCommand.tsx";
import { FileProgressLabel } from "./FileProgressLabel.tsx";
import { IconButton } from "./IconButton.tsx";
import { commandLabel, type MenuCommands } from "./menuCommands.ts";
import { MenuItems, PopoverButton, type MenuItem } from "./PopoverButton.tsx";
import { ProjectName } from "./ProjectName.tsx";
import { WindowControls } from "./WindowControls.tsx";
import styles from "./QuickMenu.module.css";
import { tr } from "../i18n.ts";

export type HeaderSaveState = "saved" | "dirty" | "saving" | "failed";

const SAVE_LABEL: Record<HeaderSaveState, string> = {
  saved: tr("quickMenu.saveLabelSaved"),
  dirty: tr("quickMenu.saveLabelDirty"),
  saving: tr("common.saving"),
  failed: tr("quickMenu.saveLabelFailed"),
};

/** ボタンの名前を出したままにするとき、文書名に残す幅（px）。 */
const NAME_WIDTH = 160;

export interface QuickMenuProps {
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
  /** メタ情報の題名（ファイル名と違うときに、名前の説明に出す）。 */
  projectTitle?: string | null;
  saveState: HeaderSaveState;
  /** 開く・保存の進み具合（長くかかるときだけ、保存ステータスの所に出す）。 */
  fileProgress?: FileProgress | null;
  saving?: boolean;
  readOnly?: boolean;
  commands: MenuCommands;
  /** 予約している録音（割り付けによらず、右の端に出す）。 */
  reservation?: ReactNode;
  /** 右クリックで、割り付けを変える所を開く。 */
  onCustomize: () => void;
}

/**
 * クイックメニュー（APP-01 v5.1, 1 行）。ウィンドウのタイトルバーを兼ねる。左・中央・右に、設定で選んだ
 * コマンドを並べる。予約している録音と、最小化・最大化・閉じるは、選び方によらず右の端に出す。
 */
export function QuickMenu(props: QuickMenuProps) {
  const { projectName, saveState, commands } = props;
  const { quick, buttonSize, uiFont } = useUiPrefs();
  const progress = useShownProgress(props.fileProgress ?? null);
  const [moved, setMoved] = useState<readonly MenuCommandId[]>([]);
  const ref = useRef<HTMLElement>(null);
  const progressing = progress !== null;

  // 収まらないものを「…」へ移す（窓の幅・名前・割り付けが替わるたびに測る）。
  useLayoutEffect(() => {
    const header = ref.current;
    if (!header) return undefined;
    const order = dropOrder(quick);
    const fit = () => {
      const more = header.querySelector<HTMLElement>("[data-more]");
      const add = header.querySelector<HTMLElement>("[data-add]");
      const next = fitQuickMenu(order, {
        fits: () => {
          const places = [header, ...header.querySelectorAll("[data-quick-place]")];
          if (places.some((el) => el.scrollWidth > el.clientWidth)) return false;
          // ボタンの名前より、文書名を読めることを先にする。
          const name = header.querySelector("[data-quick=documentName] h1 > :first-child");
          return (
            "tight" in header.dataset ||
            !name ||
            name.scrollWidth <= name.clientWidth ||
            name.clientWidth >= NAME_WIDTH
          );
        },
        setText: (shown) => {
          header.toggleAttribute("data-tight", shown === "none");
          header.dataset.commandLabels =
            shown === "none" || buttonSize === "small" ? "none" : "row";
          header.toggleAttribute("data-known-icons", shown === "most");
        },
        setHidden: (ids) => {
          for (const el of header.querySelectorAll<HTMLElement>("[data-quick]")) {
            el.hidden = ids.includes(el.dataset.quick as MenuCommandId);
          }
          if (more) more.hidden = ids.length === 0;
          // あふれているときは「＋」も「…」へ移す。
          if (add) add.hidden = ids.length > 0;
        },
      });
      setMoved((was) => (was.join() === next.join() ? was : next));
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(header);
    void window.document.fonts?.ready.then(fit);
    return () => observer.disconnect();
  }, [quick, buttonSize, uiFont, projectName, saveState, progressing, Boolean(props.reservation)]);

  const item = (id: MenuCommandId): ReactNode => {
    switch (id) {
      case "documentName":
        return <DocumentName {...props} />;
      case "saveState":
        return (
          <span
            className={`${styles.save} ${styles[saveState] ?? ""}`}
            role="status"
            title={SAVE_LABEL[saveState]}
          >
            {progress ? (
              <FileProgressLabel progress={progress} />
            ) : (
              <>
                <span className={styles.dot} aria-hidden="true" />
                <span className={styles.saveText}>{SAVE_LABEL[saveState]}</span>
              </>
            )}
          </span>
        );
      case "save":
        return <SaveButton {...props} />;
      default:
        return <CommandButton id={id} commands={commands} />;
    }
  };
  const customize: MenuItem = {
    key: "customize",
    icon: Plus,
    label: tr("quickMenu.customizeLabel"),
    divided: true,
    onSelect: props.onCustomize,
  };
  return (
    <header
      ref={ref}
      data-titlebar=""
      className={styles.header}
      aria-label={tr("common.quickMenu")}
      onContextMenu={(event) => {
        const target = event.target as Element;
        // 開いた一覧（この外に描く）と名前の欄では、ふつうの右クリックのまま。
        if (!event.currentTarget.contains(target) || target.closest("input")) return;
        event.preventDefault();
        props.onCustomize();
      }}
    >
      {QUICK_PLACES.map((place) => (
          <div key={place.id} className={`${styles.place} ${styles[place.id]}`} data-quick-place={place.id}>
            {quick[place.id].map((id) => (
              <span
                key={id}
                data-quick={id}
                className={`${styles.item} ${id === "documentName" ? styles.shrink : ""}`}
              >
                {item(id)}
              </span>
            ))}
            {place.id === "left" && (
              <span data-add="" className={styles.item}>
                <QuickAdd onArrange={props.onCustomize} />
              </span>
            )}
            {place.id === "right" && (
              <>
                <span data-more="" className={styles.item}>
                  <PopoverButton icon={Ellipsis} label={tr("quickMenu.label")}>
                    {(close) => <MenuItems close={close} items={[...menuItems(moved, commands), customize]} />}
                  </PopoverButton>
                </span>
                {props.reservation}
                <WindowControls />
              </>
            )}
          </div>
      ))}
    </header>
  );
}

/** 「…」へ移したものの一覧（割り付けの順）。 */
function menuItems(moved: readonly MenuCommandId[], commands: MenuCommands): MenuItem[] {
  return MENU_COMMANDS.filter(
    (c) => moved.includes(c.id) && c.id !== "documentName" && c.id !== "saveState",
  ).map(({ id, text }): MenuItem => {
    const now = commands.state(id);
    return {
      key: id,
      icon: now.icon,
      label: now.text ?? text,
      // 入っているものだけに印を付ける。
      checked: now.pressed || undefined,
      hint: commands.keyOf(id),
      disabled: now.disabled,
      stay: id === "zoomIn" || id === "zoomOut",
      onSelect: () => commands.run(id),
    };
  });
}

function CommandButton({ id, commands }: { id: MenuCommandId; commands: MenuCommands }) {
  const command = MENU_COMMANDS.find((c) => c.id === id)!;
  const now = commands.state(id);
  const text = now.text ?? command.text;
  return (
    <IconButton
      icon={now.icon}
      text={text}
      label={commandLabel(text, commands.keyOf(id))}
      tip={now.tip ?? command.tip}
      pressed={now.pressed}
      disabled={now.disabled}
      onPointerDown={commands.remember}
      onClick={() => commands.run(id)}
    />
  );
}

/** 保存と、保存のしかたの ▾ を 1 つのボタンに見せる。 */
function SaveButton({ saving = false, readOnly = false, commands }: QuickMenuProps) {
  return (
    <span className={styles.split} role="group" aria-label={tr("common.save")}>
      <IconButton
        icon={Save}
        text={tr("common.save")}
        label={saving ? tr("quickMenu.saveButtonLabel") : commandLabel(tr("quickMenu.saveButtonCommandLabel"), commands.keyOf("save"))}
        tip={
          readOnly
            ? tr("quickMenu.saveButtonTip")
            : tr("quickMenu.saveButtonTip2")
        }
        disabled={saving || readOnly}
        onClick={() => commands.run("save")}
      />
      <PopoverButton
        icon={ChevronDown}
        size={12}
        className={styles.more}
        label={tr("quickMenu.saveButtonLabel2")}
        disabled={saving}
      >
        {(close) => (
          <MenuItems
            close={close}
            items={[
              {
                key: "save",
                icon: Save,
                label: tr("quickMenu.saveButtonCommandLabel"),
                note: readOnly ? tr("quickMenu.saveNote") : tr("quickMenu.saveNote2"),
                hint: commands.keyOf("save"),
                disabled: readOnly,
                onSelect: () => commands.run("save"),
              },
              {
                key: "saveAs",
                icon: FilePen,
                label: tr("quickMenu.saveAsLabel"),
                note: tr("quickMenu.saveAsNote"),
                hint: commands.keyOf("saveAs"),
                onSelect: () => commands.run("saveAs"),
              },
            ]}
          />
        )}
      </PopoverButton>
    </span>
  );
}

function DocumentName({
  projectName,
  projectTitle = null,
  versionNote = "",
  unsaved = false,
  renameRequest = 0,
  onRename,
  onRenameDone,
}: QuickMenuProps) {
  const keys = useShortcutKeys("renameProject");
  const fullName = projectTitle ? tr("common.withNote", { text: projectTitle, note: projectName }) : projectName;
  return (
    <h1 className={styles.project}>
      {onRename ? (
        <ProjectName
          name={projectName}
          unsaved={unsaved}
          hint={`${fullName}\n${
            unsaved ? tr("quickMenu.documentNameHint") : tr("quickMenu.documentNameHint2")
          }${keys}`}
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
  );
}

/** 割り当てから、コマンドのキーの表記を引く。 */
export function keyOf(bindings: Bindings): MenuCommands["keyOf"] {
  return (id) => (id in bindings ? bindings[id as ShortcutAction][0] : undefined);
}
