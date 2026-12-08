import type { LeftoverView, RecoveryView } from "@desktop-asr/contract";
import { AudioWaveform, Mic, PanelLeftOpen, PanelRightOpen, Square } from "lucide-react";
import { useEffect, useState } from "react";
import type { Backend } from "../backend/index.ts";
import { AppHeader } from "../components/AppHeader.tsx";
import { AsrSettingsPane } from "../components/AsrSettingsPane.tsx";
import { ChunkList } from "../components/ChunkList.tsx";
import { Button } from "../components/Button.tsx";
import { IconButton } from "../components/IconButton.tsx";
import { ReadOnlyBanner } from "../components/ReadOnlyBanner.tsx";
import { RecoverySummary } from "../components/RecoverySummary.tsx";
import { SearchHistoryPanel } from "../components/SearchHistoryPanel.tsx";
import { StatusBar } from "../components/StatusBar.tsx";
import { Transcript } from "../components/Transcript.tsx";
import { Waveform } from "../components/Waveform.tsx";
import { formatClock } from "./format.ts";
import styles from "./MainEditor.module.css";
import {
  KEYBOARD_SHORTCUTS,
  isTypingTarget,
  shortcutActionFromEvent,
} from "./keyboardShortcuts.ts";
import type { DocumentSession } from "./useDocumentSession.ts";
import { useStreamVisuals } from "./useStreamVisuals.ts";
import {
  nextWaveformSync,
  type WaveformSyncMode,
} from "./waveformSync.ts";

const RATES = [0.5, 0.75, 1, 1.25, 1.5, 2, 3];
const VOLUMES = [0, 25, 50, 75, 100];

export interface MainEditorProps {
  backend: Backend;
  session: DocumentSession;
  versionNote?: string;
  onOpen: () => void;
  /** 開いたときの左ペイン（ホームの「検索・履歴」から来たら search）。 */
  initialLeftMode?: "chunks" | "search";
  onSave: () => void;
  onSaveAs: () => void;
  onGoHome: () => void;
  onOpenLibraries: (tab: "voiceprints" | "dictionaries" | "settings") => void;
  leftovers: LeftoverView[];
  recoveries: RecoveryView[];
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
}: MainEditorProps) {
  const stream = useStreamVisuals(backend);
  const [syncMode, setSyncMode] = useState<WaveformSyncMode>("synced");
  const [leftCollapsed, setLeftCollapsed] = useState(false);
  const [rightCollapsed, setRightCollapsed] = useState(false);
  const [waveformCollapsed, setWaveformCollapsed] = useState(false);
  const [leftMode, setLeftMode] = useState<"chunks" | "search">(initialLeftMode);
  const [focusSegmentId, setFocusSegmentId] = useState<string | null>(null);
  const [showShortcuts, setShowShortcuts] = useState(false);
  const recording = session.status?.recording.state === "recording";
  const saving = session.status?.save.state === "saving";
  const asrRunning = session.status?.asr.state === "running";
  const engineUnavailable = session.status?.engines.live === "error";
  const readOnly = Boolean(session.project?.readOnly);
  const projectName = `${session.project?.name ?? "無題"}${versionNote}`;
  const hasAudio = Boolean(session.document?.audio);

  useEffect(() => {
    const onResize = () => {
      if (window.innerWidth <= 1100) {
        setLeftCollapsed(true);
        setRightCollapsed(true);
        setWaveformCollapsed(true);
      }
    };
    onResize();
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const action = shortcutActionFromEvent(event);
      if (action === "none") return;
      const typing = isTypingTarget(event.target);
      if (typing && action !== "save") return;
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
        if (!hasAudio || asrRunning || engineUnavailable || saving || recording) {
          return;
        }
        void session.run({ type: "StartRecognition" });
      }
      if (action === "toggleLeft") setLeftCollapsed((v) => !v);
      if (action === "toggleWaveform") setWaveformCollapsed((v) => !v);
      if (action === "toggleRight") setRightCollapsed((v) => !v);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    onSave,
    onGoHome,
    session,
    hasAudio,
    asrRunning,
    engineUnavailable,
    saving,
    recording,
  ]);

  const workspaceClass = [
    styles.workspace,
    leftCollapsed ? styles.leftCollapsed : "",
    rightCollapsed ? styles.rightCollapsed : "",
  ]
    .filter(Boolean)
    .join(" ");

  const centerClass = [
    styles.center,
    waveformCollapsed ? styles.waveformCollapsed : "",
  ]
    .filter(Boolean)
    .join(" ");

  const playing = session.playback?.mode === "segmentLoop";
  const rate = session.playback?.rate ?? 1;
  const volume = session.playback?.volume ?? 1;
  const recognitionDisabledReason = readOnly
    ? session.project?.readOnly ?? "読み取り専用です"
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
        title={recognitionDisabledReason ?? "文字起こし（Ctrl+Enter）"}
        onClick={() => void session.run({ type: "StartRecognition" })}
      >
        文字起こし
      </Button>
      <Button
        variant={playing ? "primary" : "default"}
        aria-pressed={playing}
        onClick={() =>
          void session.run({
            type: "SetPlaybackMode",
            mode: playing ? "stop" : "segmentLoop",
          })
        }
      >
        ループ再生
      </Button>
      <select
        className={styles.select}
        aria-label="再生速度"
        value={RATES.includes(rate) ? rate : ""}
        onChange={(e) =>
          void session.run({ type: "SetRate", rate: Number(e.target.value) })
        }
      >
        {!RATES.includes(rate) && <option value="">{rate.toFixed(1)}×</option>}
        {RATES.map((r) => (
          <option key={r} value={r}>
            {Number.isInteger(r) ? r.toFixed(1) : r}×
          </option>
        ))}
      </select>
      <select
        className={styles.select}
        aria-label="音量"
        value={Math.round(volume * 100)}
        onChange={(e) =>
          void session.run({
            type: "SetVolume",
            volume: Number(e.target.value) / 100,
          })
        }
      >
        {VOLUMES.includes(Math.round(volume * 100)) ? null : (
          <option value={Math.round(volume * 100)}>
            音量 {Math.round(volume * 100)}%
          </option>
        )}
        {VOLUMES.map((v) => (
          <option key={v} value={v}>
            音量 {v}%
          </option>
        ))}
      </select>
      {waveformCollapsed && (
        <IconButton
          icon={AudioWaveform}
          label="波形を表示（Ctrl+2）"
          onClick={() => setWaveformCollapsed(false)}
        />
      )}
    </>
  );

  const footerStart = (
    <>
      <span className={styles.position}>
        {formatClock(stream.playbackPosition, session.document?.audio?.sampleRate ?? 16_000)}
      </span>
      <span>{playing ? "ループ再生中" : "再生停止中"}</span>
    </>
  );

  return (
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
            setLeftCollapsed(false);
            setLeftMode("search");
          } else {
            setLeftMode((m) => (m === "chunks" ? "search" : "chunks"));
          }
        }}
        onOpenSettings={() => onOpenLibraries("settings")}
        onToggleShortcuts={() => setShowShortcuts((v) => !v)}
      />
      <StatusBar
        status={session.status}
        lastResult={session.lastResult}
        inputLevel={stream.inputLevel}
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
        <div className={styles.shortcuts} role="region" aria-label="キーボード一覧">
          {KEYBOARD_SHORTCUTS.map((item) => (
            <div key={item.keys} className={styles.shortcutRow}>
              <kbd>{item.keys}</kbd>
              <span>{item.action}</span>
            </div>
          ))}
        </div>
      )}
      <div className={workspaceClass}>
        {leftCollapsed ? (
          <div className={styles.rail}>
            <IconButton
              icon={PanelLeftOpen}
              label="左ペインを開く（Ctrl+1）"
              onClick={() => setLeftCollapsed(false)}
            />
          </div>
        ) : leftMode === "chunks" ? (
          <ChunkList
            document={session.document}
            recognitionLocks={session.recognitionLocks}
            compact={false}
            readOnly={readOnly}
            onCommand={session.run}
            onCollapse={() => setLeftCollapsed(true)}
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
          />
        )}
        <div className={centerClass}>
          <Transcript
            document={session.document}
            partial={session.partial}
            onCommand={session.run}
            readOnly={saving || readOnly}
            focusSegmentId={focusSegmentId}
            followSegmentId={session.followSegmentId}
            onUserScrollTranscript={session.clearFollowSegment}
            headerActions={headerActions}
            footerStart={footerStart}
            onActiveSegment={(segmentId) => {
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
          {!waveformCollapsed && (
            <Waveform
              document={session.document}
              waveform={session.waveform}
              peaks={stream.peaks}
              playbackPosition={stream.playbackPosition}
              capturedUntil={stream.capturedUntil}
              persistedUntil={stream.persistedUntil}
              recording={recording}
              syncMode={syncMode}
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
              onCollapse={() => setWaveformCollapsed(true)}
              onCommand={session.run}
            />
          )}
        </div>
        {rightCollapsed ? (
          <div className={styles.rail}>
            <IconButton
              icon={PanelRightOpen}
              label="右ペインを開く（Ctrl+3）"
              onClick={() => setRightCollapsed(false)}
            />
          </div>
        ) : (
          <AsrSettingsPane
            settings={session.asrSettings}
            features={session.features}
            voiceprints={session.voiceprints}
            onCommand={session.run}
            onCollapse={() => setRightCollapsed(true)}
          />
        )}
      </div>
    </div>
  );
}
