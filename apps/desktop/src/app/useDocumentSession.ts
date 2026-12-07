import {
  applyPatch,
  type Command,
  type CommandResult,
  type DocumentView,
  type PartialView,
  type PlaybackView,
  type StatusView,
  type WaveformView,
} from "@desktop-asr/contract";
import { useCallback, useEffect, useRef, useState } from "react";
import type { Backend } from "../backend/index.ts";
import { PartialDisplayBuffer } from "./partialDisplay.ts";

export interface DocumentSession {
  document: DocumentView | null;
  status: StatusView | null;
  partial: PartialView | null;
  playback: PlaybackView | null;
  waveform: WaveformView | null;
  canUndo: boolean;
  canRedo: boolean;
  undoLabel: string | null;
  redoLabel: string | null;
  coreVersion: string | null;
  lastResult: CommandResult | null;
  run: (command: Command) => Promise<CommandResult>;
}

/** Backend イベントを購読し、文書・状態を React に載せる。 */
export function useDocumentSession(backend: Backend): DocumentSession {
  const [document, setDocument] = useState<DocumentView | null>(null);
  const [status, setStatus] = useState<StatusView | null>(null);
  const [partial, setPartial] = useState<PartialView | null>(null);
  const [playback, setPlayback] = useState<PlaybackView | null>(null);
  const [waveform, setWaveform] = useState<WaveformView | null>(null);
  const [canUndo, setCanUndo] = useState(false);
  const [canRedo, setCanRedo] = useState(false);
  const [undoLabel, setUndoLabel] = useState<string | null>(null);
  const [redoLabel, setRedoLabel] = useState<string | null>(null);
  const [coreVersion, setCoreVersion] = useState<string | null>(null);
  const [lastResult, setLastResult] = useState<CommandResult | null>(null);
  const partialBuffer = useRef(new PartialDisplayBuffer());
  const partialRaf = useRef<number | null>(null);

  useEffect(() => {
    void backend.contractVersion().then(setCoreVersion);
    const flushPartial = () => {
      partialRaf.current = null;
      setPartial(partialBuffer.current.takeForPaint());
    };
    const schedulePartial = () => {
      if (!partialBuffer.current.markScheduled()) return;
      partialRaf.current = requestAnimationFrame(flushPartial);
    };

    const unsubscribe = backend.subscribe((event) => {
      switch (event.type) {
        case "DocumentSnapshot":
          setDocument(event.document);
          break;
        case "DocumentPatch":
          setDocument((current) => {
            const next = current && applyPatch(current, event.patch);
            if (!next) void backend.invoke({ type: "GetDocumentSnapshot" });
            return next ?? current;
          });
          break;
        case "StatusChanged":
          setStatus(event.status);
          break;
        case "PartialUpdated":
          partialBuffer.current.push(event.partial);
          schedulePartial();
          break;
        case "PartialCleared":
          partialBuffer.current.clear(event.jobId);
          schedulePartial();
          break;
        case "PlaybackStateChanged":
          setPlayback(event.playback);
          break;
        case "WaveformChanged":
          setWaveform(event.waveform);
          break;
        case "UndoStateChanged":
          setCanUndo(event.canUndo);
          setCanRedo(event.canRedo);
          setUndoLabel(event.undoLabel);
          setRedoLabel(event.redoLabel);
          break;
        default:
          break;
      }
    });

    return () => {
      unsubscribe();
      if (partialRaf.current != null) {
        cancelAnimationFrame(partialRaf.current);
      }
    };
  }, [backend]);

  const run = useCallback(
    async (command: Command) => {
      const result = await backend.invoke(command);
      setLastResult(result);
      return result;
    },
    [backend],
  );

  return {
    document,
    status,
    partial,
    playback,
    waveform,
    canUndo,
    canRedo,
    undoLabel,
    redoLabel,
    coreVersion,
    lastResult,
    run,
  };
}
