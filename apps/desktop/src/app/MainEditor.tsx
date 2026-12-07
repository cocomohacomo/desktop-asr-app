import { CONTRACT_VERSION } from "@desktop-asr/contract";
import { useState } from "react";
import type { Backend } from "../backend/index.ts";
import { AppHeader } from "../components/AppHeader.tsx";
import { AsrSettingsPane } from "../components/AsrSettingsPane.tsx";
import { ChunkList } from "../components/ChunkList.tsx";
import { PlaybackBar } from "../components/PlaybackBar.tsx";
import { StatusBar } from "../components/StatusBar.tsx";
import { Transcript } from "../components/Transcript.tsx";
import { Waveform } from "../components/Waveform.tsx";
import styles from "./MainEditor.module.css";
import { useDocumentSession } from "./useDocumentSession.ts";
import { useStreamVisuals } from "./useStreamVisuals.ts";
import {
  nextWaveformSync,
  type WaveformSyncMode,
} from "./waveformSync.ts";

export interface MainEditorProps {
  backend: Backend;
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
 * APP-01〜03 Main Editor（録音・再生・波形・編集）。
 * pen.dev `design/desktop-asr.pen` のレイアウト（18/62/20）に合わせる。
 */
export function MainEditor({ backend }: MainEditorProps) {
  const session = useDocumentSession(backend);
  const stream = useStreamVisuals(backend);
  const [syncMode, setSyncMode] = useState<WaveformSyncMode>("synced");
  const recording = session.status?.recording.state === "recording";
  const projectName = "サンプル会議.vdoc";
  const versionNote =
    session.coreVersion && session.coreVersion !== CONTRACT_VERSION
      ? `（契約不一致 UI ${CONTRACT_VERSION} / コア ${session.coreVersion}）`
      : "";

  return (
    <div className={styles.shell}>
      <AppHeader
        projectName={`${projectName}${versionNote}`}
        saveLabel={saveLabel(session.status?.save.state)}
        recording={recording}
        inputLevel={stream.inputLevel}
        canUndo={session.canUndo}
        canRedo={session.canRedo}
        undoLabel={session.undoLabel}
        redoLabel={session.redoLabel}
        onSave={() => void session.run({ type: "Save" })}
        onUndo={() => void session.run({ type: "Undo" })}
        onRedo={() => void session.run({ type: "Redo" })}
        onStartRecording={() => void session.run({ type: "StartRecording" })}
        onStopRecording={() => void session.run({ type: "StopRecording" })}
      />
      <StatusBar status={session.status} lastResult={session.lastResult} />
      <PlaybackBar playback={session.playback} onCommand={session.run} />
      <div className={styles.workspace}>
        <ChunkList document={session.document} />
        <div className={styles.center}>
          <Transcript
            document={session.document}
            partial={session.partial}
            onCommand={session.run}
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
        <AsrSettingsPane />
      </div>
    </div>
  );
}
