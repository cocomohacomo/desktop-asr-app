import type { ChangeRecordView, Command, CommandResult, DocumentView, ProjectView } from "@desktop-asr/contract";
import {
  BookOpenCheck,
  FilePen,
  History,
  NotebookPen,
  RefreshCw,
  Save,
  UserRoundPen,
  Volume2,
  X,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useMemo, useRef, type ReactNode } from "react";
import {
  SIDE_ITEMS,
  SIDE_PANELS,
  type MenuCommandId,
  type SideItemId,
  type SidePanelTab,
} from "../app/editorCommands.ts";
import { formatShort } from "../app/format.ts";
import type { ShortcutAction } from "../app/keyboardShortcuts.ts";
import { emptyMetadata, projectFacts } from "../app/projectMetadata.ts";
import { useShortcutHint } from "../app/shortcutHints.tsx";
import { primarySpeakerLabel } from "../app/speakerText.ts";
import { formatTalkTime, speakerTalkTime, speakerUsage } from "../app/speakerUsage.ts";
import { bandColor, speakerColorIndex } from "../app/timelineView.ts";
import { useUiPrefs } from "../app/uiPrefs.ts";
import type { DocumentSession } from "../app/useDocumentSession.ts";
import { ChangeHistoryList } from "./ChangeHistoryDialog.tsx";
import { CommandCard, CommandCards } from "./CommandCard.tsx";
import { DictionaryPanel } from "./DictionaryPanel.tsx";
import { IconButton } from "./IconButton.tsx";
import { commandLabel, type MenuCommands } from "./menuCommands.ts";
import { ProjectInfoPanel } from "./ProjectInfoPanel.tsx";
import { SpeakerManager } from "./SpeakerManager.tsx";
import styles from "./SideMenu.module.css";

const isPanel = (id: SideItemId): id is SidePanelTab => SIDE_PANELS.some((p) => p.id === id);

export interface SideMenuProps {
  open: boolean;
  /** 狭い窓で、本文に重ねて出す。 */
  overlay: boolean;
  tab: SidePanelTab;
  onShow: (tab: SidePanelTab) => void;
  onClose: () => void;
  session: Pick<DocumentSession, "document" | "project" | "changeHistory" | "dictionaries" | "dictionaryTerms">;
  commands: MenuCommands;
  /** クイックメニューに文書名を出していないとき、ここに出す名前の欄。 */
  nameField?: ReactNode;
  activeSegmentId: string | null;
  selectedSegmentIds: string[];
  /** 読み取り専用・保存中で編集できない。 */
  locked: boolean;
  /** 発話だけの履歴の窓を出している（一覧の取り直しを待つ）。 */
  historyBusy: boolean;
  run: (command: Command) => Promise<CommandResult>;
  onAction: (action: ShortcutAction) => void;
  /** その発話の始めから聞く。 */
  onPlay: (segmentId: string) => void;
  onJump: (segmentId: string) => void;
  onExportHistory: (records: ChangeRecordView[]) => void;
  /** 右クリックで、並べるものを変える所を開く。 */
  onCustomize: () => void;
}

/**
 * サイドメニュー（APP-01 v5.1）。設定で選んだ見出しとコマンドを右の端に並べ、見出しを押すとパネルを開く
 * （もう一度押すと閉じる）。パネルの中は、すぐ行うコマンドをカードに、値を変える項目を一覧にする。
 */
export function SideMenu(props: SideMenuProps) {
  const { open, overlay, tab, onShow, onClose, session, commands } = props;
  const { side } = useUiPrefs();
  const toggleHint = useShortcutHint("パネルを閉じる", "togglePanel");
  const ref = useRef<HTMLElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    if (!open || !overlay) return undefined;
    // 重ねて出しているときは、ほかを押したら閉じる。
    const outside = (event: PointerEvent) => {
      const target = event.target as Element;
      if (ref.current?.contains(target) || target.closest("[data-nontext], [aria-modal]")) return;
      close.current();
    };
    window.addEventListener("pointerdown", outside, true);
    return () => window.removeEventListener("pointerdown", outside, true);
  }, [open, overlay]);
  const current = SIDE_PANELS.find((t) => t.id === tab) ?? SIDE_PANELS[0]!;
  const doc = session.document;
  if (!open && side.length === 0) return null;
  return (
    <aside ref={ref} className={styles.side} aria-label="サイドメニュー" data-focus-hide="">
      {open && (
        <section
          className={`${styles.panel} ${overlay ? styles.overlay : ""}`}
          aria-label={current.text}
          id="side-panel"
        >
          <div className={styles.head}>
            <h2 className={styles.title}>{current.text}</h2>
            <IconButton icon={X} className={styles.close} label={toggleHint} onClick={onClose} />
          </div>
          <div className={styles.body}>
            {!doc ? (
              <p className={styles.empty}>文書を開くと、ここに出ます。</p>
            ) : tab === "projectInfo" ? (
              session.project && <InfoPanel {...props} project={session.project} document={doc} />
            ) : tab === "segment" ? (
              <SegmentPanel {...props} document={doc} />
            ) : tab === "speakers" ? (
              <>
                <CommandCards>
                  <MenuCard id="toggleSpeakerNames" commands={commands} />
                  <MenuCard id="openVoiceprints" commands={commands} />
                </CommandCards>
                <SpeakerManager
                  document={doc}
                  readOnly={props.locked}
                  onCommand={props.run}
                  selectedSegmentIds={props.selectedSegmentIds}
                />
              </>
            ) : tab === "dictionary" ? (
              <>
                <CommandCards>
                  <MenuCard id="openDictionaries" commands={commands} />
                </CommandCards>
                <DictionaryPanel
                  dictionaries={session.dictionaries}
                  loaded={session.dictionaryTerms}
                  run={props.run}
                />
              </>
            ) : (
              <HistoryPanel {...props} revision={doc.docRevision} />
            )}
          </div>
        </section>
      )}
      {side.length > 0 && (
        <div
          className={styles.rail}
          role="group"
          aria-label="サイドメニューの項目"
          data-command-labels="all"
          onContextMenu={(event) => {
            event.preventDefault();
            props.onCustomize();
          }}
        >
          {side.map((id) => {
            const item = SIDE_ITEMS.find((c) => c.id === id)!;
            const now = commands.state(id);
            if (!isPanel(id)) {
              const text = now.text ?? item.text;
              return (
                <IconButton
                  key={id}
                  icon={now.icon}
                  text={text}
                  label={commandLabel(text, commands.keyOf(id))}
                  tip={now.tip ?? item.tip}
                  pressed={now.pressed}
                  disabled={now.disabled}
                  onPointerDown={commands.remember}
                  onClick={() => commands.run(id)}
                />
              );
            }
            const shown = open && tab === id;
            return (
              <IconButton
                key={id}
                icon={now.icon}
                // 幅に入らなければ「セグメント」の後ろで折り返す。
                text={item.text.replace("セグメント", "セグメント\u200b")}
                label={item.text}
                tip={item.tip}
                pressed={shown}
                aria-expanded={shown}
                aria-controls="side-panel"
                onClick={() => (shown ? onClose() : onShow(id))}
              />
            );
          })}
        </div>
      )}
    </aside>
  );
}

/** クイックメニューと同じコマンドのカード。 */
function MenuCard({ id, commands }: { id: MenuCommandId & SideItemId; commands: MenuCommands }) {
  const item = SIDE_ITEMS.find((c) => c.id === id)!;
  const now = commands.state(id);
  const text = now.text ?? item.text;
  return (
    <CommandCard
      icon={now.icon}
      text={text}
      label={commandLabel(text, commands.keyOf(id))}
      tip={now.tip ?? item.tip}
      pressed={now.pressed}
      disabled={now.disabled}
      onClick={() => commands.run(id)}
    />
  );
}

function InfoPanel({
  project,
  document,
  commands,
  nameField,
  run,
  onAction,
}: SideMenuProps & { project: ProjectView; document: DocumentView }) {
  const facts = projectFacts(project, document.audio, document.segments.length);
  return (
    <>
      {nameField && <div className={styles.fileName}>{nameField}</div>}
      <CommandCards>
        <CommandCard
          icon={FilePen}
          text="名前を変える"
          tip="ファイル名（まだ保存していなければ、保存するときの名前）を変えます。"
          disabled={Boolean(project.readOnly)}
          onClick={() => onAction("renameProject")}
        />
        <CommandCard
          icon={Save}
          text="別名で保存"
          label="名前を付けて保存"
          tip="別の名前や場所に、新しいファイルとして保存します。"
          onClick={() => onAction("saveAs")}
        />
        <MenuCard id="exportText" commands={commands} />
        <MenuCard id="copyAll" commands={commands} />
      </CommandCards>
      <ProjectInfoPanel
        metadata={project.metadata ?? emptyMetadata()}
        facts={facts}
        readOnly={Boolean(project.readOnly)}
        onSave={(metadata) => run({ type: "SetProjectMetadata", metadata })}
      />
    </>
  );
}

function HistoryPanel({
  session,
  revision,
  historyBusy,
  run,
  onExportHistory,
  onJump,
}: SideMenuProps & { revision: number }) {
  const load = useRef(run);
  load.current = run;
  // 続けて直している間は、落ち着いてから取り直す。
  useEffect(() => {
    if (historyBusy) return undefined;
    const timer = window.setTimeout(
      () => void load.current({ type: "GetChangeHistory", segmentId: null }),
      300,
    );
    return () => window.clearTimeout(timer);
  }, [revision, historyBusy]);
  return (
    <ChangeHistoryList
      segmentId={null}
      history={session.changeHistory}
      onExportCsv={onExportHistory}
      onJump={onJump}
    />
  );
}

function SegmentPanel({
  document,
  activeSegmentId,
  locked,
  commands,
  onAction,
  onPlay,
}: SideMenuProps & { document: DocumentView }) {
  const names = useMemo(() => new Map(document.speakers.map((s) => [s.id, s.name])), [document.speakers]);
  const colors = useMemo(() => speakerColorIndex(document.speakers), [document.speakers]);
  const usage = useMemo(() => speakerUsage(document.segments), [document.segments]);
  const talk = useMemo(() => speakerTalkTime(document.segments), [document.segments]);
  const total = [...talk.values()].reduce((sum, n) => sum + n, 0);
  const rate = document.audio?.sampleRate ?? 16_000;
  const segment = document.segments.find((s) => s.id === activeSegmentId);
  const action = (id: ShortcutAction, icon: LucideIcon, text: string, tip: string, off: boolean, pressed?: boolean) => (
    <CommandCard
      icon={icon}
      text={text}
      label={commandLabel(text, commands.keyOf(id as MenuCommandId))}
      tip={tip}
      pressed={pressed}
      disabled={off}
      onClick={() => onAction(id)}
    />
  );
  return (
    <>
      {segment ? (
        <>
          <p className={styles.facts}>
            <span className={styles.dot} style={{ background: bandColor(segment, colors) }} aria-hidden="true" />
            <strong>{primarySpeakerLabel(segment, names)}</strong>
            <span className={styles.when}>
              {formatShort(segment.start, rate)} から {formatTalkTime(segment.end - segment.start, rate)}
            </span>
          </p>
          <CommandCards>
            <CommandCard
              icon={Volume2}
              text="聞く"
              label="この発話を始めから聞く"
              disabled={!document.audio}
              onClick={() => onPlay(segment.id)}
            />
            {action("renameSpeaker", UserRoundPen, "話者を変える", "本文の話者名の欄を開きます。", locked)}
            {action("reRecognizeSegments", RefreshCw, "再認識", "この発話の音声を、もう一度聞き取って文字にします。", locked || !document.audio || segment.locked)}
            {action("editNote", NotebookPen, "メモ", "見出しやメモを付けます。", locked)}
            {action(
              "toggleProofread",
              BookOpenCheck,
              "校正済み",
              segment.reviewed
                ? "校正済みの印を外します。"
                : "校正済みの印を付けて、次の未校正の発話へ移ります。",
              locked,
              Boolean(segment.reviewed),
            )}
            {action("changeHistory", History, "発話の履歴", "この発話をこれまでに直した所を見ます。", false)}
          </CommandCards>
          {(segment.heading || segment.note) && (
            <dl className={styles.note}>
              {segment.heading && (
                <>
                  <dt>見出し</dt>
                  <dd>{segment.heading}</dd>
                </>
              )}
              {segment.note && (
                <>
                  <dt>メモ</dt>
                  <dd>{segment.note}</dd>
                </>
              )}
            </dl>
          )}
        </>
      ) : (
        <p className={styles.empty}>本文の発話を押すと、話者・時刻と、直すためのカードがここに出ます。</p>
      )}
      {document.speakers.length > 0 && (
        <>
          <h3 className={styles.sub}>話者ごとの発言</h3>
          <ul className={styles.speakers}>
            {document.speakers.map((s) => (
              <li key={s.id}>
                <span
                  className={styles.dot}
                  style={{ background: `var(--speaker-${colors.get(s.id) ?? 1})` }}
                  aria-hidden="true"
                />
                <span className={styles.name}>{s.name}</span>
                <span className={styles.when}>
                  {usage.get(s.id) ?? 0} 発話・{total > 0 ? Math.round(((talk.get(s.id) ?? 0) / total) * 100) : 0}%
                </span>
              </li>
            ))}
          </ul>
        </>
      )}
    </>
  );
}
