import type { ChangeRecordView, Command, CommandResult, DocumentView, ProjectView } from "@desktop-asr/contract";
import {
  BookOpenCheck,
  FilePen,
  History,
  NotebookPen,
  Pin,
  PinOff,
  RefreshCw,
  Save,
  UserRoundPen,
  Volume2,
  X,
  type LucideIcon,
} from "lucide-react";
import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
} from "react";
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
import { DEFAULT_UI_PREFS, SIDE_WIDTH_MAX, sideWidth, useUiPrefs } from "../app/uiPrefs.ts";
import { useAutoHide, type SidePanel } from "../app/useSidePanel.ts";
import type { DocumentSession } from "../app/useDocumentSession.ts";
import type { VoiceprintRequest } from "../app/voiceprintSource.ts";
import { SideAdd } from "./AddCommand.tsx";
import { ChangeHistoryList } from "./ChangeHistoryDialog.tsx";
import { CommandCard, CommandCards } from "./CommandCard.tsx";
import { DictionaryPanel } from "./DictionaryPanel.tsx";
import { IconButton } from "./IconButton.tsx";
import { commandLabel, type MenuCommands } from "./menuCommands.ts";
import { ProjectInfoPanel } from "./ProjectInfoPanel.tsx";
import { SpeakerManager } from "./SpeakerManager.tsx";
import styles from "./SideMenu.module.css";
import { tr } from "../i18n.ts";

const isPanel = (id: SideItemId): id is SidePanelTab => SIDE_PANELS.some((p) => p.id === id);

export interface SideMenuProps {
  panel: SidePanel;
  session: Pick<
    DocumentSession,
    "document" | "project" | "changeHistory" | "dictionaries" | "dictionaryTerms" | "asrSettings" | "voiceprints"
  >;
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
  /** 声紋を登録する前の確認を開く。 */
  onEnroll: (request: VoiceprintRequest) => void;
  onExportHistory: (records: ChangeRecordView[]) => void;
  /** 右クリックで、並べるものを変える所を開く。 */
  onCustomize: () => void;
}

/** パネルの左の端。ドラッグか ←→ で幅を変え、ダブルクリックで元の幅に戻す。 */
function WidthHandle({ width, min, onDrag, onDone }: {
  width: number;
  min: number;
  /** 動かしている途中の幅（null で終わり）。 */
  onDrag: (width: number | null) => void;
  onDone: (width: number) => void;
}) {
  const drag = useRef<{ x: number; from: number; to: number } | null>(null);
  const clamp = (value: number) => Math.min(SIDE_WIDTH_MAX, Math.max(min, Math.round(value)));
  const end = (event: PointerEvent<HTMLDivElement>) => {
    const moved = drag.current;
    if (!moved) return;
    drag.current = null;
    event.currentTarget.releasePointerCapture(event.pointerId);
    if (moved.to !== moved.from) onDone(moved.to);
    onDrag(null);
  };
  return (
    <div
      className={styles.handle}
      role="separator"
      aria-orientation="vertical"
      aria-label={tr("sideMenu.widthHandleLabel")}
      aria-valuemin={min}
      aria-valuemax={SIDE_WIDTH_MAX}
      aria-valuenow={width}
      title={tr("sideMenu.widthHandleTitle")}
      tabIndex={0}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.preventDefault();
        event.currentTarget.setPointerCapture(event.pointerId);
        // 窓が狭くて縮んでいるときは、見えている幅から始める。
        const shown = event.currentTarget.parentElement?.clientWidth ?? width;
        drag.current = { x: event.clientX, from: shown, to: shown };
      }}
      onPointerMove={(event) => {
        const moved = drag.current;
        if (!moved) return;
        moved.to = clamp(moved.from + moved.x - event.clientX);
        onDrag(moved.to);
      }}
      onPointerUp={end}
      onPointerCancel={end}
      onDoubleClick={() => onDone(DEFAULT_UI_PREFS.sideMenu.width)}
      onKeyDown={(event: KeyboardEvent) => {
        const step = event.key === "ArrowLeft" ? 16 : event.key === "ArrowRight" ? -16 : 0;
        if (step === 0) return;
        event.preventDefault();
        event.stopPropagation();
        onDone(clamp(width + step));
      }}
    />
  );
}

/**
 * サイドメニュー（APP-01 v5.1）。設定で選んだ見出しとコマンドを右の端に並べ、見出しを押すとパネルを開く
 * （もう一度押すと閉じる）。ピン留めしていなければ、本文に重ねて出し、マウスもフォーカスも外れると隠れる。パネルの中は、すぐ行うコマンドをカードに、値を変える項目を一覧にする。
 */
export function SideMenu(props: SideMenuProps) {
  const { panel, session, commands } = props;
  const { open, overlay, tab, show: onShow, close: onClose } = panel;
  const { side, buttonSize } = useUiPrefs();
  const toggleHint = useShortcutHint(tr("sideMenu.toggleHintUseShortcutHint"), "togglePanel");
  const width = sideWidth(panel.width, buttonSize);
  const ref = useRef<HTMLElement>(null);
  const [dragged, setDragged] = useState<number | null>(null);
  useAutoHide(ref, panel, open || side.length > 0);
  const current = SIDE_PANELS.find((t) => t.id === tab) ?? SIDE_PANELS[0]!;
  const doc = session.document;
  if (!open && side.length === 0) return null;
  return (
    <aside ref={ref} className={styles.side} aria-label={tr("common.sideMenu")} data-focus-hide="">
      {open && (
        <section
          className={`${styles.panel} ${overlay ? styles.overlay : ""}`}
          aria-label={current.text}
          id="side-panel"
          style={{ width: dragged ?? width }}
        >
          <WidthHandle width={width} min={sideWidth(0, buttonSize)} onDrag={setDragged} onDone={panel.setWidth} />
          <div className={styles.head}>
            <h2 className={styles.title}>{current.text}</h2>
            <span className={styles.headButtons}>
              {!panel.narrow && (
                <IconButton
                  icon={panel.pinned ? PinOff : Pin}
                  className={styles.close}
                  label={panel.pinned ? tr("sideMenu.label") : tr("sideMenu.label2")}
                  tip={
                    panel.pinned
                      ? tr("sideMenu.tip")
                      : tr("sideMenu.tip2")
                  }
                  pressed={panel.pinned}
                  onClick={() => panel.setPinned(!panel.pinned)}
                />
              )}
              <IconButton icon={X} className={styles.close} label={toggleHint} tip={tr("sideMenu.tip3")} onClick={onClose} />
            </span>
          </div>
          <div className={styles.body}>
            {!doc ? (
              <p className={styles.empty}>{tr("sideMenu.text")}</p>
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
                  voiceprints={session.voiceprints}
                  readOnly={props.locked}
                  onCommand={props.run}
                  activeSegmentId={props.activeSegmentId}
                  selectedSegmentIds={props.selectedSegmentIds}
                  onEnroll={props.onEnroll}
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
                  settings={session.asrSettings}
                  projectReadOnly={Boolean(session.project?.readOnly)}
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
          aria-label={tr("sideMenu.label3")}
          data-command-labels={buttonSize === "small" ? "none" : "all"}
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
                text={item.text.replace(tr("sideMenu.replace"), tr("sideMenu.replace2"))}
                label={item.text}
                tip={item.tip}
                pressed={shown}
                aria-expanded={shown}
                aria-controls="side-panel"
                onClick={() => (shown ? onClose() : onShow(id))}
              />
            );
          })}
          <SideAdd onArrange={props.onCustomize} />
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
          text={tr("sideMenu.infoPanelText")}
          tip={tr("sideMenu.infoPanelTip")}
          disabled={Boolean(project.readOnly)}
          onClick={() => onAction("renameProject")}
        />
        <CommandCard
          icon={Save}
          text={tr("sideMenu.infoPanelText2")}
          label={tr("common.saveAs")}
          tip={tr("sideMenu.infoPanelTip2")}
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
              {tr("sideMenu.segmentPanelText", { short: formatShort(segment.start, rate), talkTime: formatTalkTime(segment.end - segment.start, rate) })}
            </span>
          </p>
          <CommandCards>
            <CommandCard
              icon={Volume2}
              text={tr("sideMenu.segmentPanelText2")}
              label={tr("sideMenu.segmentPanelLabel")}
              tip={tr("sideMenu.segmentPanelTip")}
              disabled={!document.audio}
              onClick={() => onPlay(segment.id)}
            />
            {action("renameSpeaker", UserRoundPen, tr("sideMenu.renameSpeakerAction"), tr("sideMenu.renameSpeakerAction2"), locked)}
            {action("reRecognizeSegments", RefreshCw, tr("sideMenu.reRecognizeSegmentsAction"), tr("sideMenu.reRecognizeSegmentsAction2"), locked || !document.audio || segment.locked)}
            {action("editNote", NotebookPen, tr("sideMenu.editNoteAction"), tr("sideMenu.editNoteAction2"), locked)}
            {action(
              "toggleProofread",
              BookOpenCheck,
              tr("common.proofread"),
              segment.reviewed
                ? tr("sideMenu.toggleProofreadAction")
                : tr("sideMenu.toggleProofreadAction2"),
              locked,
              Boolean(segment.reviewed),
            )}
            {action("changeHistory", History, tr("sideMenu.changeHistoryAction"), tr("sideMenu.changeHistoryAction2"), false)}
          </CommandCards>
          {(segment.heading || segment.note) && (
            <dl className={styles.note}>
              {segment.heading && (
                <>
                  <dt>{tr("sideMenu.segmentPanelText3")}</dt>
                  <dd>{segment.heading}</dd>
                </>
              )}
              {segment.note && (
                <>
                  <dt>{tr("sideMenu.editNoteAction")}</dt>
                  <dd>{segment.note}</dd>
                </>
              )}
            </dl>
          )}
        </>
      ) : (
        <p className={styles.empty}>{tr("sideMenu.segmentPanelText4")}</p>
      )}
      {document.speakers.length > 0 && (
        <>
          <h3 className={styles.sub}>{tr("sideMenu.segmentPanelText5")}</h3>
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
                  {tr("sideMenu.segmentPanelText6", { count: usage.get(s.id) ?? 0, value: total > 0 ? Math.round(((talk.get(s.id) ?? 0) / total) * 100) : 0 })}
                </span>
              </li>
            ))}
          </ul>
        </>
      )}
    </>
  );
}
