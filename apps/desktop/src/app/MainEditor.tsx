import { CONTRACT_VERSION } from "@desktop-asr/contract";
import type { Backend } from "../backend/index.ts";
import { AppHeader } from "../components/AppHeader.tsx";
import { AsrSettingsPane } from "../components/AsrSettingsPane.tsx";
import { ChunkList } from "../components/ChunkList.tsx";
import { StatusBar } from "../components/StatusBar.tsx";
import { Transcript } from "../components/Transcript.tsx";
import { Waveform } from "../components/Waveform.tsx";
import styles from "./MainEditor.module.css";
import { useDocumentSession } from "./useDocumentSession.ts";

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
 * APP-01 Main Editor / Idle 相当の3ペイン画面。
 * pen.dev `design/desktop-asr.pen` のレイアウト（18/62/20）に合わせる。
 */
export function MainEditor({ backend }: MainEditorProps) {
  const session = useDocumentSession(backend);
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
        canUndo={session.canUndo}
        canRedo={session.canRedo}
        undoLabel={session.undoLabel}
        redoLabel={session.redoLabel}
        onSave={() => void session.run({ type: "Save" })}
        onUndo={() => void session.run({ type: "Undo" })}
        onRedo={() => void session.run({ type: "Redo" })}
      />
      <StatusBar status={session.status} lastResult={session.lastResult} />
      <div className={styles.workspace}>
        <ChunkList document={session.document} />
        <div className={styles.center}>
          <Transcript
            document={session.document}
            onCommand={session.run}
          />
          <Waveform document={session.document} />
        </div>
        <AsrSettingsPane />
      </div>
    </div>
  );
}
