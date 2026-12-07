import {
  applyPatch,
  type Command,
  type CommandResult,
  type DocumentView,
  type StatusView,
} from "@desktop-asr/contract";
import { useEffect, useState } from "react";
import type { Backend } from "../backend/index.ts";

export interface DocumentSession {
  document: DocumentView | null;
  status: StatusView | null;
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
  const [canUndo, setCanUndo] = useState(false);
  const [canRedo, setCanRedo] = useState(false);
  const [undoLabel, setUndoLabel] = useState<string | null>(null);
  const [redoLabel, setRedoLabel] = useState<string | null>(null);
  const [coreVersion, setCoreVersion] = useState<string | null>(null);
  const [lastResult, setLastResult] = useState<CommandResult | null>(null);

  useEffect(() => {
    void backend.contractVersion().then(setCoreVersion);
    return backend.subscribe((event) => {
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
  }, [backend]);

  const run = async (command: Command) => {
    const result = await backend.invoke(command);
    setLastResult(result);
    return result;
  };

  return {
    document,
    status,
    canUndo,
    canRedo,
    undoLabel,
    redoLabel,
    coreVersion,
    lastResult,
    run,
  };
}
