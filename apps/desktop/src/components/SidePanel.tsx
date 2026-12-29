import type { ChangeRecordView, Command, CommandResult, DocumentView } from "@desktop-asr/contract";
import {
  BookA,
  BookOpenCheck,
  History,
  NotebookPen,
  RefreshCw,
  TextSelect,
  UserRoundPen,
  UsersRound,
  Volume2,
  X,
  type LucideIcon,
} from "lucide-react";
import { useContext, useEffect, useMemo, useRef } from "react";
import { formatShort } from "../app/format.ts";
import { ShortcutBindingsContext, useShortcutHint, withShortcut } from "../app/shortcutHints.tsx";
import type { ShortcutAction } from "../app/keyboardShortcuts.ts";
import { primarySpeakerLabel } from "../app/speakerText.ts";
import { formatTalkTime, speakerTalkTime, speakerUsage } from "../app/speakerUsage.ts";
import { bandColor, speakerColorIndex } from "../app/timelineView.ts";
import type { SidePanelTab } from "../app/uiPrefs.ts";
import type { DocumentSession } from "../app/useDocumentSession.ts";
import { ChangeHistoryList } from "./ChangeHistoryDialog.tsx";
import { DictionaryPanel } from "./DictionaryPanel.tsx";
import { IconButton } from "./IconButton.tsx";
import { SpeakerManager } from "./SpeakerManager.tsx";
import styles from "./SidePanel.module.css";

const TABS: { id: SidePanelTab; text: string; title: string; icon: LucideIcon; tip: string }[] = [
  { id: "segment", text: "発話", title: "この発話", icon: TextSelect, tip: "カーソルのある発話の話者・時刻・メモを見たり、直したりします。" },
  { id: "speakers", text: "話者", title: "話者", icon: UsersRound, tip: "話者の名前を変えたり、まとめたり、消したりします。" },
  { id: "dictionary", text: "辞書", title: "辞書", icon: BookA, tip: "固有名詞や専門用語を、本文を見ながら足します。" },
  { id: "history", text: "履歴", title: "変更履歴", icon: History, tip: "これまでに直した所を一覧で見ます。" },
];

export interface SidePanelProps {
  open: boolean;
  /** 狭い窓で、本文に重ねて出す。 */
  overlay: boolean;
  tab: SidePanelTab;
  onShow: (tab: SidePanelTab) => void;
  onClose: () => void;
  session: Pick<DocumentSession, "document" | "changeHistory" | "dictionaries" | "dictionaryTerms">;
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
  onOpenDictionaries: () => void;
}

/**
 * 編集画面の右の見出しとパネル（APP-01 v5.0）。左の縦のタイムラインとぶつからないように、本文を見ながら
 * 使う道具はすべて右に置く。同じ見出しをもう一度押すと閉じる。
 */
export function SidePanel(props: SidePanelProps) {
  const { open, overlay, tab, onShow, onClose, session } = props;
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
  const current = TABS.find((t) => t.id === tab) ?? TABS[0]!;
  const doc = session.document;
  return (
    <aside ref={ref} className={styles.side} aria-label="右のパネル" data-focus-hide="">
      {open && (
        <section
          className={`${styles.panel} ${overlay ? styles.overlay : ""}`}
          aria-label={current.title}
          id="side-panel"
        >
          <div className={styles.head}>
            <h2 className={styles.title}>{current.title}</h2>
            <IconButton icon={X} className={styles.close} label={toggleHint} onClick={onClose} />
          </div>
          <div className={styles.body}>
            {!doc ? (
              <p className={styles.empty}>文書を開くと、ここに出ます。</p>
            ) : tab === "segment" ? (
              <SegmentPanel {...props} document={doc} />
            ) : tab === "speakers" ? (
              <SpeakerManager
                document={doc}
                readOnly={props.locked}
                onCommand={props.run}
                selectedSegmentIds={props.selectedSegmentIds}
              />
            ) : tab === "dictionary" ? (
              <DictionaryPanel
                dictionaries={session.dictionaries}
                loaded={session.dictionaryTerms}
                run={props.run}
                onOpenLibrary={props.onOpenDictionaries}
              />
            ) : (
              <HistoryPanel {...props} revision={doc.docRevision} />
            )}
          </div>
        </section>
      )}
      <div className={styles.rail} role="group" aria-label="右のパネルの見出し" data-command-labels="all">
        {TABS.map((t) => (
          <IconButton
            key={t.id}
            icon={t.icon}
            text={t.text}
            label={t.title}
            tip={t.tip}
            pressed={open && tab === t.id}
            aria-expanded={open && tab === t.id}
            aria-controls="side-panel"
            onClick={() => (open && tab === t.id ? onClose() : onShow(t.id))}
          />
        ))}
      </div>
    </aside>
  );
}

function HistoryPanel({
  session,
  revision,
  historyBusy,
  run,
  onExportHistory,
  onJump,
}: SidePanelProps & { revision: number }) {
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
  onAction,
  onPlay,
}: SidePanelProps & { document: DocumentView }) {
  const bindings = useContext(ShortcutBindingsContext);
  const names = useMemo(() => new Map(document.speakers.map((s) => [s.id, s.name])), [document.speakers]);
  const colors = useMemo(() => speakerColorIndex(document.speakers), [document.speakers]);
  const usage = useMemo(() => speakerUsage(document.segments), [document.segments]);
  const talk = useMemo(() => speakerTalkTime(document.segments), [document.segments]);
  const total = [...talk.values()].reduce((sum, n) => sum + n, 0);
  const rate = document.audio?.sampleRate ?? 16_000;
  const segment = document.segments.find((s) => s.id === activeSegmentId);
  const action = (id: ShortcutAction, icon: LucideIcon, text: string, tip: string, off: boolean, pressed?: boolean) => (
    <IconButton
      icon={icon}
      size={16}
      text={text}
      label={withShortcut(text, bindings, id)}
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
          <div className={styles.actions} data-command-labels="row">
            <IconButton
              icon={Volume2}
              size={16}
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
          </div>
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
        <p className={styles.empty}>本文の発話を押すと、話者・時刻と、直すためのボタンがここに出ます。</p>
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
