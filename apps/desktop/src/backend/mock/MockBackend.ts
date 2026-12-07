// Mock Backend（UI担当）。Tauri なしでブラウザ・Storybook から画面を確認するための実装。
import {
  CONTRACT_VERSION,
  type Command,
  type CommandResult,
  type CoreEvent,
  type DocumentView,
  type SegmentView,
  type StatusView,
  type StreamEvent,
} from "@desktop-asr/contract";
import type { Backend, Unsubscribe } from "../Backend.ts";
import { type ScenarioName, loadScenario } from "./scenarios.ts";
import { applyTextOps, graphemes, joinGraphemes } from "./textOps.ts";

/** 状態を変えずに受理するコマンド（再生操作等、表示確認では結果を問わないもの）。 */
const ACCEPTED_WITHOUT_EFFECT = new Set<Command["type"]>([
  "SetPlaybackMode",
  "SetLoopSegment",
  "Seek",
  "SetRate",
  "SetVolume",
]);

interface HistoryEntry {
  document: DocumentView;
  label: string;
}

function cloneDocument(document: DocumentView): DocumentView {
  return structuredClone(document);
}

function replaceSegment(
  document: DocumentView,
  segmentId: string,
  next: SegmentView,
): DocumentView {
  const index = document.segments.findIndex((s) => s.id === segmentId);
  if (index < 0) return document;
  const segments = [...document.segments];
  segments[index] = next;
  return { ...document, segments };
}

function speakerSpansForText(
  text: string,
  speakerId: string | null,
): SegmentView["speakerSpans"] {
  return [{ from: 0, to: graphemes(text).length, speakerId }];
}

export function createMockBackend(name: ScenarioName = "idle"): Backend {
  const scenario = loadScenario(name);
  let document = cloneDocument(scenario.document);
  let status: StatusView = structuredClone(scenario.status);
  const undoStack: HistoryEntry[] = [];
  const redoStack: HistoryEntry[] = [];
  const handlers = new Set<(event: CoreEvent) => void>();

  const emit = (events: CoreEvent[], to: Iterable<(e: CoreEvent) => void>) =>
    queueMicrotask(() => {
      for (const handler of to) for (const event of events) handler(event);
    });

  const emitAll = (events: CoreEvent[]) => emit(events, handlers);

  const undoEvent = (): CoreEvent => ({
    type: "UndoStateChanged",
    canUndo: undoStack.length > 0,
    canRedo: redoStack.length > 0,
    undoLabel: undoStack.at(-1)?.label ?? null,
    redoLabel: redoStack.at(-1)?.label ?? null,
  });

  const snapshot = (): CoreEvent[] => [
    { type: "DocumentSnapshot", document: cloneDocument(document) },
    undoEvent(),
    { type: "StatusChanged", status: structuredClone(status) },
  ];

  const pushHistory = (label: string) => {
    undoStack.push({ document: cloneDocument(document), label });
    redoStack.length = 0;
  };

  const markDirty = () => {
    status = {
      ...status,
      save: { state: "dirty", lastSavedAt: status.save.lastSavedAt },
    };
  };

  const patchSegment = (
    segmentId: string,
    mutate: (segment: SegmentView) => SegmentView | null,
    label: string,
  ): CommandResult => {
    const index = document.segments.findIndex((s) => s.id === segmentId);
    const current = index >= 0 ? document.segments[index] : undefined;
    if (!current) {
      return {
        status: "rejected",
        code: "NoTargetSegment",
        message: "対象の Segment がありません。",
      };
    }
    if (current.locked) {
      return {
        status: "rejected",
        code: "Locked",
        message: "再認識中のため操作できません。",
      };
    }
    const next = mutate(current);
    if (!next) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "対象が見つからないか、適用できませんでした。",
      };
    }
    const baseRevision = document.docRevision;
    const afterId = index > 0 ? document.segments[index - 1]!.id : null;
    pushHistory(label);
    document = {
      ...replaceSegment(document, segmentId, next),
      docRevision: baseRevision + 1,
    };
    markDirty();
    emitAll([
      {
        type: "DocumentPatch",
        patch: {
          baseRevision,
          docRevision: document.docRevision,
          segmentBlocks: [
            {
              afterId,
              removeIds: [segmentId],
              insert: [next],
            },
          ],
        },
      },
      undoEvent(),
      { type: "StatusChanged", status: structuredClone(status) },
    ]);
    return { status: "accepted" };
  };

  return {
    kind: "mock",
    contractVersion: async () => CONTRACT_VERSION,
    async invoke(command: Command): Promise<CommandResult> {
      if (command.type === "GetDocumentSnapshot") {
        emitAll(snapshot());
        return { status: "accepted" };
      }
      if (ACCEPTED_WITHOUT_EFFECT.has(command.type)) {
        return { status: "accepted" };
      }

      if (command.type === "Save") {
        status = {
          ...status,
          save: {
            state: "saved",
            lastSavedAt: new Date().toISOString(),
          },
        };
        emitAll([
          { type: "StatusChanged", status: structuredClone(status) },
          {
            type: "Notice",
            level: "info",
            code: "saved",
            message: "保存しました。",
          },
        ]);
        return { status: "accepted" };
      }

      if (command.type === "Undo") {
        const entry = undoStack.pop();
        if (!entry) {
          return {
            status: "rejected",
            code: "InvariantViolation",
            message: "取り消す操作がありません。",
          };
        }
        redoStack.push({
          document: cloneDocument(document),
          label: entry.label,
        });
        document = entry.document;
        markDirty();
        emitAll([
          { type: "DocumentSnapshot", document: cloneDocument(document) },
          undoEvent(),
          { type: "StatusChanged", status: structuredClone(status) },
        ]);
        return { status: "accepted" };
      }

      if (command.type === "Redo") {
        const entry = redoStack.pop();
        if (!entry) {
          return {
            status: "rejected",
            code: "InvariantViolation",
            message: "やり直す操作がありません。",
          };
        }
        undoStack.push({
          document: cloneDocument(document),
          label: entry.label,
        });
        document = entry.document;
        markDirty();
        emitAll([
          { type: "DocumentSnapshot", document: cloneDocument(document) },
          undoEvent(),
          { type: "StatusChanged", status: structuredClone(status) },
        ]);
        return { status: "accepted" };
      }

      if (command.type === "CommitSegmentEdit") {
        if (command.baseDocRevision !== document.docRevision) {
          return {
            status: "rejected",
            code: "StaleRevision",
            message: "文書が更新されています。最新の内容でやり直してください。",
          };
        }
        if (status.save.state === "saving") {
          return {
            status: "rejected",
            code: "Saving",
            message: "保存が終わるまで編集できません。",
          };
        }
        const segmentIds = new Set(
          command.ops.flatMap((op) => {
            if (op.kind === "insert") return [op.at.segmentId];
            return [op.range.start.segmentId, op.range.end.segmentId];
          }),
        );
        if (segmentIds.size !== 1) {
          return {
            status: "rejected",
            code: "InvariantViolation",
            message: "Mock では1つの Segment への編集のみ扱います。",
          };
        }
        const segmentId = [...segmentIds][0]!;
        return patchSegment(
          segmentId,
          (segment) => {
            const text = applyTextOps(segment.text, segmentId, command.ops);
            if (text === null) return null;
            const speakerId = segment.speakerSpans[0]?.speakerId ?? null;
            return {
              ...segment,
              text,
              editProtected: true,
              autoReplaced: undefined,
              suggestions: [],
              speakerSpans: speakerSpansForText(text, speakerId),
            };
          },
          "本文編集",
        );
      }

      if (command.type === "ApplySuggestion") {
        if (command.baseDocRevision !== document.docRevision) {
          return {
            status: "rejected",
            code: "StaleRevision",
            message: "文書が更新されています。最新の内容でやり直してください。",
          };
        }
        return patchSegment(
          command.segmentId,
          (segment) => {
            const suggestion = segment.suggestions.find(
              (s) => s.id === command.suggestionId,
            );
            if (!suggestion) return null;
            const parts = graphemes(segment.text);
            if (
              suggestion.from < 0 ||
              suggestion.to < suggestion.from ||
              suggestion.to > parts.length
            ) {
              return null;
            }
            const text = joinGraphemes([
              ...parts.slice(0, suggestion.from),
              ...graphemes(suggestion.replacement),
              ...parts.slice(suggestion.to),
            ]);
            const speakerId = segment.speakerSpans[0]?.speakerId ?? null;
            return {
              ...segment,
              text,
              editProtected: true,
              autoReplaced: undefined,
              suggestions: [],
              speakerSpans: speakerSpansForText(text, speakerId),
            };
          },
          "提案を適用",
        );
      }

      if (command.type === "DismissSuggestion") {
        const segment = document.segments.find((s) => s.id === command.segmentId);
        const target = segment?.suggestions.find(
          (s) => s.id === command.suggestionId,
        );
        if (!segment || !target) {
          return {
            status: "rejected",
            code: "UnknownItem",
            message: "提案が見つかりません。",
          };
        }
        return patchSegment(
          command.segmentId,
          (current) => {
            const remaining = current.suggestions.filter(
              (s) => !(s.from === target.from && s.to === target.to),
            );
            return { ...current, suggestions: remaining };
          },
          "提案を取り下げ",
        );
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
