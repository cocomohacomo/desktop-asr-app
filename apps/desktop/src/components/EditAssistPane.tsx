import type {
  Command,
  CommandResult,
  DocumentView,
  PartialView,
  RecognitionLock,
} from "@desktop-asr/contract";
import { PanelLeftClose, Search, Users } from "lucide-react";
import { useMemo, useState } from "react";
import {
  chunkProgress,
  partialTail,
} from "../app/chunkFeedback.ts";
import { formatClock } from "../app/format.ts";
import { loadPref, savePref } from "../app/localPref.ts";
import { useShortcutHint } from "../app/shortcutHints.tsx";
import type { NoticeItem } from "../app/useDocumentSession.ts";
import { Button } from "./Button.tsx";
import {
  ChunkList,
  newChunkPaneMemory,
  type ChunkPaneMemory,
} from "./ChunkList.tsx";
import { ChunkLiveSummary } from "./ChunkLiveSummary.tsx";
import { IconButton } from "./IconButton.tsx";
import { ReviewQueue } from "./ReviewQueue.tsx";
import { SegmentActions } from "./SegmentActions.tsx";
import { SpeakerManager } from "./SpeakerManager.tsx";
import { SpeakerView } from "./SpeakerView.tsx";
import { Toggle } from "./Toggle.tsx";
import styles from "./EditAssistPane.module.css";

export type AssistView = "speakers" | "chunks";

const VIEW_KEY = "desktop-asr.leftView";

export function loadAssistView(): AssistView {
  return loadPref(VIEW_KEY) === "chunks" ? "chunks" : "speakers";
}

/** 左ペインを閉じて開き直したときに戻す状態（MainEditor が持つ）。 */
export interface EditAssistMemory {
  chunks: ChunkPaneMemory;
  speakerOpen: Map<string, boolean>;
}

export function newEditAssistMemory(): EditAssistMemory {
  return { chunks: newChunkPaneMemory(), speakerOpen: new Map() };
}

export interface EditAssistPaneProps {
  document: DocumentView | null;
  partial: PartialView | null;
  recognitionLocks: RecognitionLock[];
  recording: boolean;
  asrRunning: boolean;
  readOnly: boolean;
  onCommand: (command: Command) => Promise<CommandResult>;
  onCollapse: () => void;
  onOpenSearch: () => void;
  /** 本文で選んだ発話（本文の左の欄・話者別の一覧と共有）。 */
  selectedSegments: ReadonlySet<string>;
  onSelectedSegmentsChange: (next: Set<string>) => void;
  /** 選んだチャンク（波形と共有）。 */
  selectedChunks: ReadonlySet<string>;
  onSelectedChunksChange: (next: Set<string>) => void;
  activeSegmentId: string | null;
  onJumpToSegment: (segmentId: string) => void;
  showSpeakers: boolean;
  onShowSpeakersChange: (value: boolean) => void;
  termSuggestions: NoticeItem[];
  onAcceptTerm: (notice: NoticeItem) => void;
  onDismissTerm: (id: number) => void;
  memory: EditAssistMemory;
}

/**
 * 左ペイン「編集支援」（v2.10）。本文を直すときに使う機能をまとめる。
 * - 今の認識（ASR のリアルタイムフィードバック）
 * - 確認（提案・自動置換・話者未割当・辞書への追加候補を巡る）
 * - 選んだ発話の操作（結合・試聴・声紋登録・話者の変更）
 * - 話者別 ⇔ チャンク別の一覧（話者の表示・話者の管理）
 */
export function EditAssistPane(props: EditAssistPaneProps) {
  const {
    document,
    partial,
    recording,
    asrRunning,
    readOnly,
    onCommand,
    memory,
  } = props;
  const closeHint = useShortcutHint("左ペインを閉じる", "toggleLeft");
  const [view, setViewState] = useState<AssistView>(loadAssistView);
  const setView = (next: AssistView) => {
    setViewState(next);
    savePref(VIEW_KEY, next);
  };
  const [speakerOpen, setSpeakerOpen] = useState(
    () => new Map(memory.speakerOpen),
  );
  const [managing, setManaging] = useState(false);
  /** 「エラー」を押したら、チャンク別をエラーで絞り込んで開き直す。 */
  const [chunkKey, setChunkKey] = useState(0);
  const chunks = document?.chunks ?? [];
  const segments = document?.segments ?? [];
  const rate = document?.audio?.sampleRate ?? 16_000;
  const progress = useMemo(() => chunkProgress(chunks), [chunks]);
  const partialText = partial?.text.trim() ? partialTail(partial.text) : null;
  const liveState = recording ? "recording" : asrRunning ? "running" : "idle";

  return (
    <aside className={styles.pane} aria-label="編集支援">
      <div className={styles.header}>
        <h2 className={styles.title}>編集支援</h2>
        <span className={styles.headerActions}>
          <IconButton
            icon={Search}
            label="検索・履歴"
            onClick={props.onOpenSearch}
          />
          <IconButton
            icon={PanelLeftClose}
            label={closeHint}
            onClick={props.onCollapse}
          />
        </span>
      </div>

      <div className={styles.top}>
        <ChunkLiveSummary
          state={liveState}
          progress={progress}
          partialText={partialText}
          lastSegment={segments.at(-1) ?? null}
          sampleRate={rate}
          onShowErrors={() => {
            memory.chunks.filter = "error";
            setChunkKey((k) => k + 1);
            setView("chunks");
          }}
          onJumpToSegment={props.onJumpToSegment}
        />
        <ReviewQueue
          segments={segments}
          activeSegmentId={props.activeSegmentId}
          onJumpToSegment={props.onJumpToSegment}
          termSuggestions={props.termSuggestions}
          onAcceptTerm={props.onAcceptTerm}
          onDismissTerm={props.onDismissTerm}
        />
        {document && props.selectedSegments.size > 0 && (
          <SegmentActions
            document={document}
            selected={props.selectedSegments}
            readOnly={readOnly}
            onCommand={onCommand}
            onClear={() => props.onSelectedSegmentsChange(new Set())}
          />
        )}
      </div>

      <div className={styles.viewBar}>
        <span className={styles.segmented} role="group" aria-label="一覧の表示">
          <button
            type="button"
            aria-pressed={view === "speakers"}
            onClick={() => setView("speakers")}
          >
            話者別
          </button>
          <button
            type="button"
            aria-pressed={view === "chunks"}
            onClick={() => setView("chunks")}
          >
            チャンク別
          </button>
        </span>
        {view === "speakers" && (
          <span className={styles.viewTools}>
            <span className={styles.option}>
              本文に話者を表示
              <Toggle
                checked={props.showSpeakers}
                label="本文に話者を表示"
                onChange={props.onShowSpeakersChange}
              />
            </span>
            <Button
              disabled={!document}
              title="話者の作成・改名・統合・削除・役割"
              onClick={() => setManaging(true)}
            >
              <Users size={14} aria-hidden="true" />
              話者を管理
            </Button>
          </span>
        )}
      </div>

      {view === "speakers" ? (
        <div className={styles.scroll}>
          <SpeakerView
            document={document}
            activeSegmentId={props.activeSegmentId}
            selected={props.selectedSegments}
            onSelect={props.onSelectedSegmentsChange}
            onJumpToSegment={props.onJumpToSegment}
            onCommand={onCommand}
            open={speakerOpen}
            onOpenChange={(key, open) =>
              setSpeakerOpen((m) => {
                const next = new Map(m).set(key, open);
                memory.speakerOpen = next;
                return next;
              })
            }
          />
        </div>
      ) : (
        <ChunkList
          key={chunkKey}
          document={document}
          recognitionLocks={props.recognitionLocks}
          recording={recording}
          partial={partial}
          readOnly={readOnly}
          onCommand={onCommand}
          selected={props.selectedChunks}
          onSelectedChange={props.onSelectedChunksChange}
          activeSegmentId={props.activeSegmentId}
          onJumpToSegment={props.onJumpToSegment}
          memory={memory.chunks}
        />
      )}

      <div className={styles.footer}>
        <span>音声全体</span>
        <span className={styles.total}>
          {document?.audio
            ? formatClock(document.audio.totalSamples, rate)
            : "—"}
        </span>
      </div>

      {managing && document && (
        <SpeakerManager
          document={document}
          readOnly={readOnly}
          onCommand={onCommand}
          onClose={() => setManaging(false)}
          selectedSegmentIds={[...props.selectedSegments]}
        />
      )}
    </aside>
  );
}
