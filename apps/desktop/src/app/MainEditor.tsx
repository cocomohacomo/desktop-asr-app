import { useState } from "react";
import type { Backend } from "../backend/index.ts";
import type { LeftoverView } from "@desktop-asr/contract";
import { AppHeader } from "../components/AppHeader.tsx";
import { AsrSettingsPane } from "../components/AsrSettingsPane.tsx";
import { ChunkList } from "../components/ChunkList.tsx";
import { LeftoverBanner } from "../components/LeftoverBanner.tsx";
import { PlaybackBar } from "../components/PlaybackBar.tsx";
import { StatusBar } from "../components/StatusBar.tsx";
import { Transcript } from "../components/Transcript.tsx";
import { Waveform } from "../components/Waveform.tsx";
import styles from "./MainEditor.module.css";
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
 * APP-01〜06 Main Editor（録音・再生・波形・編集・保存）。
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
  const recording = session.status?.recording.state === "recording";
  const saving = session.status?.save.state === "saving";
  const projectName = `${session.project?.name ?? "無題"}${versionNote}`;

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
      <PlaybackBar playback={session.playback} onCommand={session.run} />
      <div className={styles.workspace}>
        <ChunkList document={session.document} />
        <div className={styles.center}>
          <Transcript
            document={session.document}
            partial={session.partial}
            onCommand={session.run}
            readOnly={saving}
          />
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
        </div>
        <AsrSettingsPane
          settings={session.asrSettings}
          features={session.features}
          onCommand={session.run}
        />
      </div>
    </div>
  );
}
