// Mock Backend（UI担当）。Tauri なしでブラウザ・Storybook から画面を確認するための実装。
import {
  CONTRACT_VERSION,
  type Command,
  type CommandResult,
  type CoreEvent,
  type StreamEvent,
} from "@desktop-asr/contract";
import type { Backend, Unsubscribe } from "../Backend.ts";
import { type ScenarioName, loadScenario } from "./scenarios.ts";

/** 状態を変えずに受理するコマンド（再生操作等、表示確認では結果を問わないもの）。 */
const ACCEPTED_WITHOUT_EFFECT = new Set<Command["type"]>([
  "SetPlaybackMode",
  "SetLoopSegment",
  "Seek",
  "SetRate",
  "SetVolume",
]);

export function createMockBackend(name: ScenarioName = "idle"): Backend {
  const scenario = loadScenario(name);
  const handlers = new Set<(event: CoreEvent) => void>();

  const snapshot = (): CoreEvent[] => [
    { type: "DocumentSnapshot", document: scenario.document },
    {
      type: "UndoStateChanged",
      canUndo: false,
      canRedo: false,
      undoLabel: null,
      redoLabel: null,
    },
    { type: "StatusChanged", status: scenario.status },
  ];
  // 実機と同じく、イベントは非同期に届ける。
  const emit = (events: CoreEvent[], to: Iterable<(e: CoreEvent) => void>) =>
    queueMicrotask(() => {
      for (const handler of to) for (const event of events) handler(event);
    });

  return {
    kind: "mock",
    contractVersion: async () => CONTRACT_VERSION,
    async invoke(command: Command): Promise<CommandResult> {
      if (command.type === "GetDocumentSnapshot") {
        emit(snapshot(), handlers);
        return { status: "accepted" };
      }
      if (ACCEPTED_WITHOUT_EFFECT.has(command.type)) {
        return { status: "accepted" };
      }
      return {
        status: "rejected",
        code: "NotImplemented",
        message: `Mock では ${command.type} をまだ扱いません。`,
      };
    },
    subscribe(handler: (event: CoreEvent) => void): Unsubscribe {
      handlers.add(handler);
      emit(snapshot(), [handler]);
      return () => handlers.delete(handler);
    },
    subscribeStream(_handler: (event: StreamEvent) => void): Unsubscribe {
      return () => {};
    },
  };
}
