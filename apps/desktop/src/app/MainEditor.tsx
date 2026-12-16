import type {
  LeftoverView,
  RecordingState,
  RecoveryView,
} from "@desktop-asr/contract";
import { Mic, PanelLeftOpen, PanelRightOpen, Square } from "lucide-react";
import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import type { Backend } from "../backend/index.ts";
import { AppHeader } from "../components/AppHeader.tsx";
import { AsrSettingsPane } from "../components/AsrSettingsPane.tsx";
import { ShortcutSettings } from "../components/ShortcutSettings.tsx";
import { nextRecordingNote } from "./recordingStatus.ts";
import { loadSegmentGap, saveSegmentGap } from "./segmentGap.ts";
import { loadPartialRate, savePartialRate } from "./typewriter.ts";
import { nextChunkSelection } from "../components/ChunkList.tsx";
import {
  EditAssistPane,
  newEditAssistMemory,
} from "../components/EditAssistPane.tsx";
import { loadPref, savePref } from "./localPref.ts";
import { acceptTermSuggestion } from "./termSuggestion.ts";

const SHOW_SPEAKERS_KEY = "desktop-asr.showSpeakers";
import { SettingsPanel } from "../components/SettingsPanel.tsx";
import { PaneResizer } from "../components/PaneResizer.tsx";
import { usePaneLayout } from "./usePaneLayout.ts";
import { Button } from "../components/Button.tsx";
import { IconButton } from "../components/IconButton.tsx";
import { PlaybackControls } from "../components/PlaybackControls.tsx";
import { ReadOnlyBanner } from "../components/ReadOnlyBanner.tsx";
import { RecoverySummary } from "../components/RecoverySummary.tsx";
import { SearchHistoryPanel } from "../components/SearchHistoryPanel.tsx";
import { StatusBar, type StatusBarProps } from "../components/StatusBar.tsx";
import { Transcript } from "../components/Transcript.tsx";
import { Waveform, type WaveformProps } from "../components/Waveform.tsx";
import {
  editorStateLabel,
  nextSaveBanner,
  SAVE_BANNER_TEXT,
  type SaveBanner,
  type SaveSnapshot,
  transcriptTitle,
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
  isTypingTarget,
  shortcutActionFromEvent,
} from "./keyboardShortcuts.ts";
import type { DocumentSession } from "./useDocumentSession.ts";
import {
  type StreamStore,
  useStreamStore,
  useStreamValue,
} from "./useStreamVisuals.ts";
import { nextWaveformSync, type WaveformSyncMode } from "./waveformSync.ts";

export interface MainEditorProps {
  backend: Backend;
  session: DocumentSession;
  versionNote?: string;
  onOpen: () => void;
  /** 開いたときの左ペイン。 */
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
  onOpen,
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
  const [syncMode, setSyncMode] = useState<WaveformSyncMode>("synced");
  const panes = usePaneLayout();
  const { leftCollapsed, rightCollapsed } = panes;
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
  /** 選んだチャンク（左の一覧と右の波形で共有）。 */
  const [selectedChunks, setSelectedChunks] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  /** 左ペインの開け閉め・絞り込み・スクロール（閉じて開き直したときに戻す, G6）。 */
  const assistMemory = useRef(newEditAssistMemory());
  /** 本文で選んだ発話（本文の左の欄・左ペインの話者別と共有。操作は左ペイン）。 */
  const [selectedSegments, setSelectedSegmentsState] = useState<
    ReadonlySet<string>
  >(() => new Set());
  const setSelectedSegments = (next: Set<string>) => {
    setSelectedSegmentsState(next);
    // 操作は左ペインにあるので、選んだら左ペインを出す。
    if (next.size > 0) {
      if (panes.leftCollapsed) panes.setCollapsed("left", false);
      setLeftMode("chunks");
    }
  };
  const [showSpeakers, setShowSpeakers] = useState(
    () => loadPref(SHOW_SPEAKERS_KEY) !== "0",
  );
  const [leftMode, setLeftMode] = useState<"chunks" | "search">(
    initialLeftMode,
  );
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
      if (action === "toggleLeft") panes.toggle("left");
      if (action === "toggleRight" || action === "toggleWaveform") {
        panes.toggle("right");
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
    panes.toggle,
  ]);

  const workspaceClass = [
    styles.workspace,
    leftCollapsed ? styles.leftCollapsed : "",
    rightCollapsed ? styles.rightCollapsed : "",
  ]
    .filter(Boolean)
    .join(" ");

  const centerClass = styles.center;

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

  const footerStart = (
    <>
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
          canUndo={session.canUndo}
          canRedo={session.canRedo}
          undoLabel={session.undoLabel}
          redoLabel={session.redoLabel}
          saving={saving}
          readOnly={readOnly}
          searchOpen={!leftCollapsed && leftMode === "search"}
          onOpen={onOpen}
          onSave={onSave}
          onSaveAs={onSaveAs}
          onUndo={() => void session.run({ type: "Undo" })}
          onRedo={() => void session.run({ type: "Redo" })}
          onGoHome={onGoHome}
          onToggleSearch={() => {
            if (leftCollapsed) {
              panes.setCollapsed("left", false);
              setLeftMode("search");
            } else {
              setLeftMode((m) => (m === "chunks" ? "search" : "chunks"));
            }
          }}
          settingsOpen={settingsOpen}
          onOpenSettings={() => setSettingsOpen((v) => !v)}
          onToggleShortcuts={() => setShowShortcuts((v) => !v)}
        />
        <StreamStatusBar
          store={stream}
          status={session.status}
          lastResult={session.lastResult}
          recordingNote={recordingNote}
          onAction={runNoticeAction}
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
        <div
          className={workspaceClass}
          style={
            {
              "--pane-left-width": `${panes.leftWidth}px`,
              "--pane-right-width": `${panes.rightWidth}px`,
            } as CSSProperties
          }
        >
          {!leftCollapsed && (
            <PaneResizer
              side="left"
              width={panes.leftWidth}
              onResize={(w) => panes.resize("left", w)}
              onCommit={(w) => panes.commit("left", w)}
            />
          )}
          {!rightCollapsed && (
            <PaneResizer
              side="right"
              width={panes.rightWidth}
              onResize={(w) => panes.resize("right", w)}
              onCommit={(w) => panes.commit("right", w)}
            />
          )}
          {leftCollapsed ? (
            <div className={styles.rail}>
              <IconButton
                icon={PanelLeftOpen}
                label={`編集支援を開く（${keysLabel(bindings, "toggleLeft")}）`}
                onClick={() => panes.setCollapsed("left", false)}
              />
            </div>
          ) : leftMode === "chunks" ? (
            <EditAssistPane
              document={session.document}
              partial={session.partial}
              recognitionLocks={session.recognitionLocks}
              recording={recording}
              asrRunning={asrRunning}
              readOnly={readOnly}
              onCommand={session.run}
              onCollapse={() => panes.setCollapsed("left", true)}
              onOpenSearch={() => setLeftMode("search")}
              selectedSegments={selectedSegments}
              onSelectedSegmentsChange={setSelectedSegments}
              selectedChunks={selectedChunks}
              onSelectedChunksChange={setSelectedChunks}
              activeSegmentId={activeSegmentId}
              onJumpToSegment={setFocusSegmentId}
              showSpeakers={showSpeakers}
              onShowSpeakersChange={(value) => {
                setShowSpeakers(value);
                savePref(SHOW_SPEAKERS_KEY, value ? "1" : "0");
              }}
              termSuggestions={session.notices.filter(
                (n) => n.code === "termSuggested" && n.term,
              )}
              onAcceptTerm={(notice) =>
                acceptTermSuggestion(
                  notice,
                  session.dictionaries,
                  session.run,
                  session.dismissNotice,
                )
              }
              onDismissTerm={session.dismissNotice}
              memory={assistMemory.current}
            />
          ) : (
            <SearchHistoryPanel
              document={session.document}
              project={session.project}
              onCommand={session.run}
              onJumpToSegment={(id) => {
                setFocusSegmentId(id);
                setLeftMode("chunks");
              }}
              onBack={() => setLeftMode("chunks")}
            />
          )}
          <div className={centerClass}>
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
              headerActions={headerActions}
              footerStart={footerStart}
              title={transcriptTitle(saving)}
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
          {rightCollapsed ? (
            <div className={styles.rail}>
              <IconButton
                icon={PanelRightOpen}
                label={`波形を開く（${keysLabel(bindings, "toggleRight")}）`}
                onClick={() => panes.setCollapsed("right", false)}
              />
            </div>
          ) : (
            <StreamWaveform
              store={stream}
              document={session.document}
              waveform={session.waveform}
              recording={recording}
              syncMode={syncMode}
              selectedChunkIds={selectedChunks}
              onSelectChunk={(chunkId, event) =>
                setSelectedChunks((current) =>
                  nextChunkSelection(current, chunkId, event),
                )
              }
              onUserScroll={() =>
                setSyncMode((m) =>
                  nextWaveformSync(m, { type: "userScrolledWaveform" }),
                )
              }
              onResync={() =>
                setSyncMode((m) =>
                  nextWaveformSync(m, { type: "requestResync" }),
                )
              }
              onCommand={session.run}
              activeSegmentId={activeSegmentId}
              recognitionLocks={session.recognitionLocks}
              readOnly={readOnly || saving}
              onCollapse={() => panes.setCollapsed("right", true)}
            />
          )}
        </div>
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
              paneWidths={{
                left: panes.leftWidth,
                right: panes.rightWidth,
                onPreset: panes.applyPreset,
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

type StreamFields =
  | "peaks"
  | "peaksRequestId"
  | "playbackPosition"
  | "capturedUntil"
  | "persistedUntil";

function StreamWaveform({
  store,
  ...props
}: Omit<WaveformProps, StreamFields> & { store: StreamStore }) {
  const peaks = useStreamValue(store, (v) => v.peaks);
  const peaksRequestId = useStreamValue(store, (v) => v.peaksRequestId);
  const playbackPosition = useStreamValue(store, (v) => v.playbackPosition);
  const capturedUntil = useStreamValue(store, (v) => v.capturedUntil);
  const persistedUntil = useStreamValue(store, (v) => v.persistedUntil);
  return (
    <Waveform
      {...props}
      peaks={peaks}
      peaksRequestId={peaksRequestId}
      playbackPosition={playbackPosition}
      capturedUntil={capturedUntil}
      persistedUntil={persistedUntil}
    />
  );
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
