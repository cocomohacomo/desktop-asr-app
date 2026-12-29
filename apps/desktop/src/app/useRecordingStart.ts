import { useEffect, useRef } from "react";
import { emptyMetadata, localTimestamp } from "./projectMetadata.ts";
import type { DocumentSession } from "./useDocumentSession.ts";

/**
 * このアプリで録音を始めた時刻を、文書情報の「録音開始時刻」に入れる（タイムラインの録音時刻の表示に使う）。
 * 利用者がもう入れている文書では変えない。
 */
export function useRecordingStart(
  session: Pick<DocumentSession, "project" | "run">,
  recordingState: string,
) {
  const previous = useRef(recordingState);
  /** 録音が始まった時刻。文書の情報が届いたら入れる。 */
  const startedAt = useRef<Date | null>(null);
  const { project } = session;
  useEffect(() => {
    const was = previous.current;
    previous.current = recordingState;
    if (recordingState === "recording" && was !== "recording" && was !== "paused") {
      startedAt.current = new Date();
    } else if (recordingState === "idle" || recordingState === "error") startedAt.current = null;
    if (!startedAt.current || !project) return;
    const recordedAt = localTimestamp(startedAt.current);
    startedAt.current = null;
    const metadata = project.metadata ?? emptyMetadata();
    if (project.readOnly || metadata.recordedAt) return;
    void session.run({ type: "SetProjectMetadata", metadata: { ...metadata, recordedAt } });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [recordingState, project]);
}
