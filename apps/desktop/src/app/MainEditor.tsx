import type {
  LeftoverView,
  RecordingState,
  RecoveryView,
} from "@desktop-asr/contract";
import { Mic, Square } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import type { Backend } from "../backend/index.ts";
import { AppHeader, type HeaderSaveState } from "../components/AppHeader.tsx";
import { AsrSettingsPane } from "../components/AsrSettingsPane.tsx";
import { ShortcutSettings } from "../components/ShortcutSettings.tsx";
import { nextRecordingNote } from "./recordingStatus.ts";
import { loadSegmentGap, saveSegmentGap } from "./segmentGap.ts";
import { loadPartialRate, savePartialRate } from "./typewriter.ts";
import { loadPref } from "./localPref.ts";
import { nextInOrder, reviewQueues } from "./editAssist.ts";

const SHOW_SPEAKERS_KEY = "desktop-asr.showSpeakers";
import { SettingsPanel } from "../components/SettingsPanel.tsx";
import { Button } from "../components/Button.tsx";
import { IconButton } from "../components/IconButton.tsx";
import { PlaybackControls } from "../components/PlaybackControls.tsx";
import { ReadOnlyBanner } from "../components/ReadOnlyBanner.tsx";
import { RecoverySummary } from "../components/RecoverySummary.tsx";
import { SearchHistoryPanel } from "../components/SearchHistoryPanel.tsx";
import { StatusBar, type StatusBarProps } from "../components/StatusBar.tsx";
import { LeaderLines } from "../components/LeaderLines.tsx";
import { Timeline } from "../components/Timeline.tsx";
import { Transcript } from "../components/Transcript.tsx";
import { loadTimelineZoom } from "./timelineView.ts";
import {
  editorStateLabel,
  nextSaveBanner,
  SAVE_BANNER_TEXT,
  type SaveBanner,
  type SaveSnapshot,
} from "./editorState.ts";
import { formatClock } from "./format.ts";
import type { NoticeAction } from "./noticeGuide.ts";
import { ShortcutBindingsContext } from "./shortcutHints.tsx";
import transcriptStyles from "../components/Transcript.module.css";
import styles from "./MainEditor.module.css";
import { decideEditKey } from "./editKeyPolicy.ts";
import {
  keysLabel,
  resolveBindings,
  isCleanSegmentTarget,
  isTypingTarget,
  shortcutActionFromEvent,
} from "./keyboardShortcuts.ts";
import type { DocumentSession } from "./useDocumentSession.ts";
import {
  type StreamStore,
  useStreamStore,
  useStreamValue,
} from "./useStreamVisuals.ts";

export interface MainEditorProps {
  backend: Backend;
  session: DocumentSession;
  versionNote?: string;
  /** 旧ヘッダーの「開く」。v3.0 ではワークスペースから開く（未使用）。 */
  onOpen?: () => void;
  /** 開いたときに検索・履歴を出す（"search"）。 */
  initialLeftMode?: "chunks" | "search";
  onSave: () => void;
  onSaveAs: () => void;
  onGoHome: () => void;
  onOpenLibraries: (tab: "voiceprints" | "dictionaries" | "settings") => void;
  leftovers: LeftoverView[];
  recoveries: RecoveryView[];
  /** 増えるたびに設定のパネルを開く（知らせの「認識設定を開く」, C1）。 */
  asrSettingsRequest?: number;
}

/**
 * APP-01〜07 Main Editor（録音・再生・波形・編集・保存・検索・狭い幅）。
 */
export function MainEditor({
  backend,
  session,
  versionNote = "",
  initialLeftMode = "chunks",
  onSave,
  onSaveAs,
  onGoHome,
  onOpenLibraries,
  leftovers,
  recoveries,
  asrSettingsRequest = 0,
}: MainEditorProps) {
  // 再生位置・入力レベル・波形は使う部品だけが購読する（毎フレームの全体再描画を避ける）。
  const stream = useStreamStore(backend);
  // 認識設定と情報は右上の歯車のメニュー（設定のパネル）にまとめる。
  const [settingsOpen, setSettingsOpen] = useState(false);
  // 知らせの「認識設定を開く」（C1）: 設定のパネルを開く。
  useEffect(() => {
    if (asrSettingsRequest) setSettingsOpen(true);
  }, [asrSettingsRequest]);
  const runNoticeAction = (action: NoticeAction) => {
    if (action === "saveAs") onSaveAs();
    else if (action === "openAsrSettings") setSettingsOpen(true);
    else onOpenLibraries("settings");
  };
  /** 本文で選んだ発話（段落頭の名前で選ぶ。操作は段階 7 でショートカットへ）。 */
  const [selectedSegments, setSelectedSegments] = useState<
    ReadonlySet<string>
  >(() => new Set());
  // 「本文に話者を表示」は段階 7 で Alt+S のメニューへ移す。いまは保存値を読むだけ。
  const [showSpeakers] = useState(
    () => loadPref(SHOW_SPEAKERS_KEY) !== "0",
  );
  const [timelineZoom, setTimelineZoom] = useState(loadTimelineZoom);
  const timelineScrollRef = useRef<HTMLDivElement>(null);
  /** 本文のその発話へ移る（同じ発話へ続けて移るときも scrollIntoView させる）。 */
  const jumpToSegment = (segmentId: string) => {
    setFocusSegmentId(null);
    queueMicrotask(() => setFocusSegmentId(segmentId));
  };
  /** 検索・履歴（重ねて出すパネル）。 */
  const [searchOpen, setSearchOpen] = useState(initialLeftMode === "search");
  const [focusSegmentId, setFocusSegmentId] = useState<string | null>(null);
  const [activeSegmentId, setActiveSegmentId] = useState<string | null>(null);
  const [showShortcuts, setShowShortcuts] = useState(false);
  const [partialRate, setPartialRate] = useState(loadPartialRate);
  const [segmentGap, setSegmentGap] = useState(loadSegmentGap);
  const [recordingNote, setRecordingNote] = useState<string | null>(null);
  const recordingState = session.status?.recording.state ?? null;
  const previousRecording = useRef<RecordingState | null>(null);
  useEffect(() => {
    setRecordingNote((current) =>
      nextRecordingNote(previousRecording.current, recordingState, current),
    );
    previousRecording.current = recordingState;
  }, [recordingState]);
  const bindings = useMemo(
    () => resolveBindings(session.keyBindings),
    [session.keyBindings],
  );
  const [editingDraft, setEditingDraft] = useState(false);
  const [saveBanner, setSaveBanner] = useState<SaveBanner | null>(null);
  const previousSave = useRef<SaveSnapshot | undefined>(undefined);
  const saveState = session.status?.save.state;
  const lastSavedAt = session.status?.save.lastSavedAt;
  useEffect(() => {
    if (saveState === undefined) return;
    // 失敗の理由はコアの Notice（saveFailed / saveConflict）の本文。
    const failure = [...session.notices]
      .reverse()
      .find((n) => n.code === "saveFailed" || n.code === "saveConflict");
    const next = { state: saveState, lastSavedAt };
    setSaveBanner((current) =>
      nextSaveBanner(
        current,
        previousSave.current,
        next,
        failure?.message ?? null,
      ),
    );
    previousSave.current = next;
  }, [saveState, lastSavedAt, session.notices]);
  const recording = session.status?.recording.state === "recording";
  const saving = session.status?.save.state === "saving";
  const asrRunning = session.status?.asr.state === "running";
  const engineUnavailable = session.status?.engines.live === "error";
  const readOnly = Boolean(session.project?.readOnly);
  const projectName = `${session.project?.name ?? "無題"}${versionNote}`;
  const hasAudio = Boolean(session.document?.audio);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const decision = decideEditKey({
        surface: "window",
        key: event.key,
        shiftKey: event.shiftKey,
        altKey: event.altKey,
        ctrlKey: event.ctrlKey,
        metaKey: event.metaKey,
        composing: event.isComposing,
        hasRange: false,
        inSegmentText: false,
        inField: false,
        typing: isTypingTarget(event.target),
        cleanSegment: isCleanSegmentTarget(event.target),
        readOnly: false,
        shortcut: shortcutActionFromEvent(event, bindings),
        atStart: false,
        atEnd: false,
      });
      if (decision.type !== "shortcut") return;
      const action = decision.action;
      event.preventDefault();
      if (action === "save") onSave();
      if (action === "undo") void session.run({ type: "Undo" });
      if (action === "redo") void session.run({ type: "Redo" });
      if (action === "home") onGoHome();
      if (action === "togglePlayback") {
        const playing = session.playback?.mode === "segmentLoop";
        void session.run({
          type: "SetPlaybackMode",
          mode: playing ? "stop" : "segmentLoop",
        });
      }
      if (action === "startRecognition") {
        if (
          !hasAudio ||
          asrRunning ||
          engineUnavailable ||
          saving ||
          recording
        ) {
          return;
        }
        void session.run({ type: "StartRecognition" });
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    bindings,
    onSave,
    onGoHome,
    session,
    hasAudio,
    asrRunning,
    engineUnavailable,
    saving,
    recording,
  ]);


  const playing = session.playback?.mode === "segmentLoop";
  const recognitionDisabledReason = readOnly
    ? (session.project?.readOnly ?? "読み取り専用です")
    : engineUnavailable
      ? "認識エンジンが使えません"
      : asrRunning
        ? "認識中です"
        : recording
          ? "録音中です"
          : saving
            ? "保存中です"
            : !hasAudio
              ? "音声がありません（先に取り込むか録音してください）"
              : undefined;

  const headerActions = (
    <>
      <IconButton
        icon={recording ? Square : Mic}
        label={recording ? "録音を止める" : "録音を始める"}
        outlined
        tone="recording"
        pressed={recording}
        disabled={readOnly || (!recording && (asrRunning || saving))}
        onClick={() =>
          void session.run({
            type: recording ? "StopRecording" : "StartRecording",
          })
        }
      />
      <Button
        disabled={recognitionDisabledReason !== undefined}
        title={
          recognitionDisabledReason ??
          `文字起こし（${keysLabel(bindings, "startRecognition")}）`
        }
        onClick={() => void session.run({ type: "StartRecognition" })}
      >
        文字起こし
      </Button>
      <PlaybackControls playback={session.playback} onCommand={session.run} />
    </>
  );

  const saveStateView: HeaderSaveState =
    session.status?.save.state === "saving"
      ? "saving"
      : session.status?.save.state === "failed"
        ? "failed"
        : session.status?.save.state === "dirty"
          ? "dirty"
          : "saved";
  const segments = session.document?.segments ?? [];
  const reviewIds = useMemo(() => {
    const queues = reviewQueues(segments);
    const ids = new Set(Object.values(queues).flat());
    return segments.filter((s) => ids.has(s.id)).map((s) => s.id);
  }, [segments]);
  const goNextReview = () => {
    const next = nextInOrder(
      segments.map((s) => s.id),
      reviewIds,
      activeSegmentId,
    );
    if (next) {
      jumpToSegment(next);
      setActiveSegmentId(next);
    }
  };

  const statusTrailing = (
    <>
      <button
        type="button"
        className={styles.review}
        disabled={reviewIds.length === 0}
        title="次の要確認箇所へ（提案・自動置換・未割当・ロック）"
        onClick={goNextReview}
      >
        要確認 {reviewIds.length}
      </button>
      <span className={styles.position}>
        <PlaybackClock
          store={stream}
          sampleRate={session.document?.audio?.sampleRate ?? 16_000}
        />
      </span>
      <span>
        {editorStateLabel({
          saving,
          recording,
          locked: session.recognitionLocks.length > 0,
          editing: editingDraft,
          playing,
        })}
      </span>
    </>
  );

  return (
    <ShortcutBindingsContext.Provider value={bindings}>
      <div className={styles.shell}>
        <AppHeader
          projectName={projectName}
          saveState={saveStateView}
          canUndo={session.canUndo}
          canRedo={session.canRedo}
          undoLabel={session.undoLabel}
          redoLabel={session.redoLabel}
          saving={saving}
          readOnly={readOnly}
          searchOpen={searchOpen}
          controls={headerActions}
          onSave={onSave}
          onSaveAs={onSaveAs}
          onUndo={() => void session.run({ type: "Undo" })}
          onRedo={() => void session.run({ type: "Redo" })}
          onGoHome={onGoHome}
          onToggleSearch={() => setSearchOpen((v) => !v)}
          settingsOpen={settingsOpen}
          onOpenSettings={() => setSettingsOpen((v) => !v)}
          onToggleShortcuts={() => setShowShortcuts((v) => !v)}
        />
        {session.project?.readOnly && (
          <ReadOnlyBanner
            reason={session.project.readOnly}
            onSaveAs={onSaveAs}
          />
        )}
        <RecoverySummary
          recoveries={recoveries}
          leftovers={leftovers}
          onGoHome={onGoHome}
        />
        {showShortcuts && (
          <ShortcutSettings
            overrides={session.keyBindings}
            onCommand={session.run}
          />
        )}
        <div className={styles.editor}>
          <Timeline
            document={session.document}
            playback={session.playback}
            store={stream}
            zoom={timelineZoom}
            onZoomChange={setTimelineZoom}
            activeSegmentId={activeSegmentId}
            selectedSegments={selectedSegments}
            onSeek={(position) =>
              void session.run({ type: "Seek", position: Math.round(position) })
            }
            onJumpToSegment={jumpToSegment}
            scrollRef={timelineScrollRef}
            readOnly={saving || readOnly}
            recognitionLocks={session.recognitionLocks}
            onMoveBoundary={async (chunkId, to) => {
              const result = await session.run({
                type: "MoveChunkBoundary",
                chunkId,
                to: Math.round(to),
              });
              return result.status === "rejected"
                ? result.message || "境界を動かせません"
                : null;
            }}
            onExitBoundary={() => {
              if (activeSegmentId) jumpToSegment(activeSegmentId);
            }}
          />
          <LeaderLines
            document={session.document}
            zoom={timelineZoom}
            timelineRef={timelineScrollRef}
            activeSegmentId={activeSegmentId}
            selectedSegments={selectedSegments}
          />
            <Transcript
              document={session.document}
              partial={session.partial}
              partialRate={partialRate}
              segmentGap={segmentGap}
              onCommand={session.run}
              readOnly={saving || readOnly}
              focusSegmentId={focusSegmentId}
              followSegmentId={session.followSegmentId}
              onUserScrollTranscript={session.clearFollowSegment}
              onEditingChange={setEditingDraft}
              selectedSegments={selectedSegments}
              onSelectedSegmentsChange={setSelectedSegments}
              showSpeakers={showSpeakers}
              banner={
                saveBanner && (
                  <SaveBannerView
                    banner={saveBanner}
                    onClose={() => setSaveBanner(null)}
                  />
                )
              }
              onActiveSegment={(segmentId) => {
                setActiveSegmentId(segmentId);
                if (
                  session.playback?.mode === "segmentLoop" &&
                  segmentId &&
                  session.playback.segmentId !== segmentId
                ) {
                  void session.run({
                    type: "SetLoopSegment",
                    segmentId,
                  });
                }
              }}
            />
        </div>
        <StreamStatusBar
          store={stream}
          status={session.status}
          lastResult={session.lastResult}
          recordingNote={recordingNote}
          onAction={runNoticeAction}
        >
          {statusTrailing}
        </StreamStatusBar>
        {searchOpen && (
          <SettingsPanel
            label="検索・履歴"
            onClose={() => setSearchOpen(false)}
          >
            <SearchHistoryPanel
              document={session.document}
              project={session.project}
              onCommand={session.run}
              onJumpToSegment={(id) => {
                setFocusSegmentId(id);
                setSearchOpen(false);
              }}
              onBack={() => setSearchOpen(false)}
            />
          </SettingsPanel>
        )}
        {settingsOpen && (
          <SettingsPanel onClose={() => setSettingsOpen(false)}>
            <AsrSettingsPane
              settings={session.asrSettings}
              features={session.features}
              voiceprints={session.voiceprints}
              status={session.status}
              partialRate={partialRate}
              onPartialRate={(rate) => {
                setPartialRate(rate);
                savePartialRate(rate);
              }}
              segmentGap={segmentGap}
              onSegmentGap={(gap) => {
                setSegmentGap(gap);
                saveSegmentGap(gap);
              }}
              onCommand={session.run}
              onCollapse={() => setSettingsOpen(false)}
              onOpenAllSettings={() => {
                setSettingsOpen(false);
                onOpenLibraries("settings");
              }}
              onOpenLibrary={(tab) => {
                setSettingsOpen(false);
                onOpenLibraries(tab);
              }}
            />
          </SettingsPanel>
        )}
      </div>
    </ShortcutBindingsContext.Provider>
  );
}

function PlaybackClock({
  store,
  sampleRate,
}: {
  store: StreamStore;
  sampleRate: number;
}) {
  const position = useStreamValue(store, (v) => v.playbackPosition);
  return <>{formatClock(position, sampleRate)}</>;
}

function StreamStatusBar({
  store,
  ...props
}: Omit<StatusBarProps, "inputLevel"> & { store: StreamStore }) {
  const inputLevel = useStreamValue(store, (v) => v.inputLevel);
  return <StatusBar {...props} inputLevel={inputLevel} />;
}


/** 保存中の編集の一時停止と保存範囲・保存の結果（pen.dev APP-06）。 */
function SaveBannerView({
  banner,
  onClose,
}: {
  banner: SaveBanner;
  onClose: () => void;
}) {
  if (banner.kind === "saving") {
    return (
      <div className={transcriptStyles.banner} role="status">
        <span className={transcriptStyles.bannerTitle}>
          {SAVE_BANNER_TEXT.savingLock}
        </span>
        <span>{SAVE_BANNER_TEXT.savingSnapshot}</span>
      </div>
    );
  }
  const failed = banner.kind === "failed";
  return (
    <div
      className={`${transcriptStyles.banner} ${
        failed ? transcriptStyles.bannerFailed : transcriptStyles.bannerSaved
      }`}
      role={failed ? "alert" : "status"}
    >
      <span className={transcriptStyles.bannerRow}>
        <span className={transcriptStyles.bannerTitle}>
          {failed
            ? `${SAVE_BANNER_TEXT.failedTitle}${banner.reason ? ` · ${banner.reason}` : ""}`
            : SAVE_BANNER_TEXT.savedTitle}
        </span>
        <span className={styles.bannerSpacer} />
        <Button onClick={onClose}>閉じる</Button>
      </span>
      <span>
        {failed ? SAVE_BANNER_TEXT.failedBody : SAVE_BANNER_TEXT.savedBody}
      </span>
    </div>
  );
}
