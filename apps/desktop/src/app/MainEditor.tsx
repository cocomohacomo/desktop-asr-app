import type { LeftoverView } from "@desktop-asr/contract";
import { useEffect, useState } from "react";
import type { Backend } from "../backend/index.ts";
import { AppHeader } from "../components/AppHeader.tsx";
import { AsrSettingsPane } from "../components/AsrSettingsPane.tsx";
import { ChunkList } from "../components/ChunkList.tsx";
import { LeftoverBanner } from "../components/LeftoverBanner.tsx";
import { PlaybackBar } from "../components/PlaybackBar.tsx";
import { SearchHistoryPanel } from "../components/SearchHistoryPanel.tsx";
import { StatusBar } from "../components/StatusBar.tsx";
import { Transcript } from "../components/Transcript.tsx";
import { Waveform } from "../components/Waveform.tsx";
import styles from "./MainEditor.module.css";
import {
  KEYBOARD_SHORTCUTS,
  shortcutActionFromEvent,
} from "./keyboardShortcuts.ts";
import type { DocumentSession } from "./useDocumentSession.ts";
import { useStreamVisuals } from "./useStreamVisuals.ts";
import {
  nextWaveformSync,
  type WaveformSyncMode,
} from "./waveformSync.ts";

export interface MainEditorProps {
  backend: Backend;
  session: DocumentSession;
  versionNote?: string;
  onSave: () => void;
  onGoHome: () => void;
  onOpenLibraries: (tab: "voiceprints" | "dictionaries" | "settings") => void;
  leftovers: LeftoverView[];
  onRecoverLeftover: (leftoverId: string) => void;
}

function saveLabel(
  state: string | undefined,
): string {
  switch (state) {
    case "saving":
      return "保存中";
    case "dirty":
      return "未保存";
    case "failed":
      return "保存失敗";
    case "saved":
    default:
      return "保存済み";
  }
}

/**
 * APP-01〜07 Main Editor（録音・再生・波形・編集・保存・検索・狭い幅）。
 */
export function MainEditor({
  backend,
  session,
  versionNote = "",
  onSave,
  onGoHome,
  onOpenLibraries,
  leftovers,
  onRecoverLeftover,
}: MainEditorProps) {
  const stream = useStreamVisuals(backend);
  const [syncMode, setSyncMode] = useState<WaveformSyncMode>("synced");
  const [leftCollapsed, setLeftCollapsed] = useState(false);
  const [rightCollapsed, setRightCollapsed] = useState(false);
  const [waveformCollapsed, setWaveformCollapsed] = useState(false);
  const [leftMode, setLeftMode] = useState<"chunks" | "search">("chunks");
  const [focusSegmentId, setFocusSegmentId] = useState<string | null>(null);
  const [showShortcuts, setShowShortcuts] = useState(false);
  const recording = session.status?.recording.state === "recording";
  const saving = session.status?.save.state === "saving";
  const projectName = `${session.project?.name ?? "無題"}${versionNote}`;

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
      const target = event.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.isContentEditable)
      ) {
        if (action !== "save") return;
      }
      event.preventDefault();
      if (action === "save") onSave();
      if (action === "undo") void session.run({ type: "Undo" });
      if (action === "redo") void session.run({ type: "Redo" });
      if (action === "home") onGoHome();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onSave, onGoHome, session]);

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

  return (
    <div className={styles.shell}>
      <AppHeader
        projectName={projectName}
        saveLabel={saveLabel(session.status?.save.state)}
        recording={recording}
        inputLevel={stream.inputLevel}
        canUndo={session.canUndo}
        canRedo={session.canRedo}
        undoLabel={session.undoLabel}
        redoLabel={session.redoLabel}
        saving={saving}
        onSave={onSave}
        onUndo={() => void session.run({ type: "Undo" })}
        onRedo={() => void session.run({ type: "Redo" })}
        onStartRecording={() => void session.run({ type: "StartRecording" })}
        onStopRecording={() => void session.run({ type: "StopRecording" })}
        onGoHome={onGoHome}
        onOpenLibraries={() => onOpenLibraries("voiceprints")}
      />
      <StatusBar status={session.status} lastResult={session.lastResult} />
      <LeftoverBanner
        leftovers={leftovers}
        onCommand={session.run}
        onRecover={onRecoverLeftover}
      />
      <div className={styles.toolbar}>
        <button
          type="button"
          className={styles.tool}
          onClick={() => setLeftCollapsed((v) => !v)}
        >
          {leftCollapsed ? "左ペインを開く" : "左ペインを閉じる"}
        </button>
        <button
          type="button"
          className={styles.tool}
          onClick={() =>
            setLeftMode((m) => (m === "chunks" ? "search" : "chunks"))
          }
        >
          {leftMode === "chunks" ? "検索・履歴" : "チャンク一覧"}
        </button>
        <button
          type="button"
          className={styles.tool}
          onClick={() => setWaveformCollapsed((v) => !v)}
        >
          {waveformCollapsed ? "波形を表示" : "波形を隠す"}
        </button>
        <button
          type="button"
          className={styles.tool}
          onClick={() => setRightCollapsed((v) => !v)}
        >
          {rightCollapsed ? "右ペインを開く" : "右ペインを閉じる"}
        </button>
        <button
          type="button"
          className={styles.tool}
          onClick={() => setShowShortcuts((v) => !v)}
        >
          ショートカット
        </button>
      </div>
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
      <PlaybackBar playback={session.playback} onCommand={session.run} />
      <div className={workspaceClass}>
        {!leftCollapsed &&
          (leftMode === "chunks" ? (
            <ChunkList
              document={session.document}
              recognitionLocks={session.recognitionLocks}
              compact={false}
              onCommand={session.run}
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
          ))}
        <div className={centerClass}>
          <Transcript
            document={session.document}
            partial={session.partial}
            onCommand={session.run}
            readOnly={saving}
            focusSegmentId={focusSegmentId}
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
              onCommand={session.run}
            />
          )}
        </div>
        {!rightCollapsed && (
          <AsrSettingsPane
            settings={session.asrSettings}
            features={session.features}
            onCommand={session.run}
          />
        )}
      </div>
    </div>
  );
}
