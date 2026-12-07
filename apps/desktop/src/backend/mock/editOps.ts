// Segment 分割・結合・話者割当の Mock（APP-04）。
import type {
  Command,
  CommandResult,
  CoreEvent,
  DocumentView,
  SegmentView,
  StatusView,
} from "@desktop-asr/contract";
import { graphemes, joinGraphemes } from "./textOps.ts";
import { id } from "./scenarios.ts";

export interface EditMutators {
  getDocument: () => DocumentView;
  setDocument: (document: DocumentView) => void;
  getStatus: () => StatusView;
  setStatus: (status: StatusView) => void;
  pushHistory: (label: string) => void;
  undoEvent: () => CoreEvent;
  emitAll: (events: CoreEvent[]) => void;
  nextSegmentSerial: () => number;
  bumpSegmentSerial: () => void;
  markDirty: () => void;
}

function rejectStale(base: number, current: number): CommandResult | null {
  if (base !== current) {
    return {
      status: "rejected",
      code: "StaleRevision",
      message: "文書が更新されています。最新の内容でやり直してください。",
    };
  }
  return null;
}

export function handleEditCommand(
  command: Command,
  mutators: EditMutators,
): CommandResult | null {
  if (command.type === "SplitSegment") {
    const document = mutators.getDocument();
    const stale = rejectStale(command.baseDocRevision, document.docRevision);
    if (stale) return stale;
    const index = document.segments.findIndex(
      (s) => s.id === command.at.segmentId,
    );
    const segment = index >= 0 ? document.segments[index] : undefined;
    if (!segment) {
      return {
        status: "rejected",
        code: "NoTargetSegment",
        message: "対象の Segment がありません。",
      };
    }
    if (segment.locked) {
      return {
        status: "rejected",
        code: "Locked",
        message: "再認識中のため操作できません。",
      };
    }
    const parts = graphemes(segment.text);
    if (command.at.offset <= 0 || command.at.offset >= parts.length) {
      return {
        status: "rejected",
        code: "SplitAtEdge",
        message: "Segment の端では分割できません。",
      };
    }
    const leftText = joinGraphemes(parts.slice(0, command.at.offset));
    const rightText = joinGraphemes(parts.slice(command.at.offset));
    const mid = Math.floor((segment.start + segment.end) / 2);
    const left: SegmentView = {
      ...segment,
      text: leftText,
      end: mid,
      speakerSpans: [
        {
          from: 0,
          to: graphemes(leftText).length,
          speakerId: segment.speakerSpans[0]?.speakerId ?? null,
        },
      ],
      suggestions: [],
      autoReplaced: undefined,
      editProtected: true,
    };
    const rightId = id("s", mutators.nextSegmentSerial());
    mutators.bumpSegmentSerial();
    const right: SegmentView = {
      ...segment,
      id: rightId,
      text: rightText,
      start: mid,
      speakerSpans: [
        {
          from: 0,
          to: graphemes(rightText).length,
          speakerId: segment.speakerSpans[0]?.speakerId ?? null,
        },
      ],
      suggestions: [],
      autoReplaced: undefined,
      editProtected: true,
    };
    const baseRevision = document.docRevision;
    const afterId = index > 0 ? document.segments[index - 1]!.id : null;
    const segments = [...document.segments];
    segments.splice(index, 1, left, right);
    mutators.pushHistory("Segment 分割");
    mutators.setDocument({
      ...document,
      segments,
      docRevision: baseRevision + 1,
    });
    mutators.markDirty();
    mutators.emitAll([
      {
        type: "DocumentPatch",
        patch: {
          baseRevision,
          docRevision: baseRevision + 1,
          segmentBlocks: [
            {
              afterId,
              removeIds: [segment.id],
              insert: [left, right],
            },
          ],
        },
      },
      mutators.undoEvent(),
      {
        type: "StatusChanged",
        status: structuredClone(mutators.getStatus()),
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "MergeSegments") {
    const document = mutators.getDocument();
    const stale = rejectStale(command.baseDocRevision, document.docRevision);
    if (stale) return stale;
    if (command.segmentIds.length < 2) {
      return {
        status: "rejected",
        code: "InvariantViolation",
        message: "結合には 2 件以上の Segment が必要です。",
      };
    }
    const indices = command.segmentIds.map((sid) =>
      document.segments.findIndex((s) => s.id === sid),
    );
    if (indices.some((i) => i < 0)) {
      return {
        status: "rejected",
        code: "NoTargetSegment",
        message: "対象の Segment がありません。",
      };
    }
    const ordered = [...indices].sort((a, b) => a - b);
    for (let i = 1; i < ordered.length; i += 1) {
      if (ordered[i] !== ordered[i - 1]! + 1) {
        return {
          status: "rejected",
          code: "MergeNotAdjacent",
          message: "隣り合う Segment だけ結合できます。",
        };
      }
    }
    const targets = ordered.map((i) => document.segments[i]!);
    if (targets.some((s) => s.locked)) {
      return {
        status: "rejected",
        code: "Locked",
        message: "再認識中のため操作できません。",
      };
    }
    const first = targets[0]!;
    const text = targets.map((s) => s.text).join("");
    const merged: SegmentView = {
      ...first,
      text,
      end: targets.at(-1)!.end,
      chunkIds: [...new Set(targets.flatMap((s) => s.chunkIds))],
      speakerSpans: [
        {
          from: 0,
          to: graphemes(text).length,
          speakerId: first.speakerSpans[0]?.speakerId ?? null,
        },
      ],
      suggestions: [],
      autoReplaced: undefined,
      editProtected: true,
    };
    const baseRevision = document.docRevision;
    const afterId =
      ordered[0]! > 0 ? document.segments[ordered[0]! - 1]!.id : null;
    const segments = document.segments.filter(
      (s) => !command.segmentIds.includes(s.id),
    );
    const insertAt = ordered[0]!;
    segments.splice(insertAt, 0, merged);
    mutators.pushHistory("Segment 結合");
    mutators.setDocument({
      ...document,
      segments,
      docRevision: baseRevision + 1,
    });
    mutators.markDirty();
    mutators.emitAll([
      {
        type: "DocumentPatch",
        patch: {
          baseRevision,
          docRevision: baseRevision + 1,
          segmentBlocks: [
            {
              afterId,
              removeIds: command.segmentIds,
              insert: [merged],
            },
          ],
        },
      },
      mutators.undoEvent(),
      {
        type: "StatusChanged",
        status: structuredClone(mutators.getStatus()),
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "MergeChunks") {
    const document = mutators.getDocument();
    const stale = rejectStale(command.baseDocRevision, document.docRevision);
    if (stale) return stale;
    if (command.chunkIds.length < 2) {
      return {
        status: "rejected",
        code: "InvariantViolation",
        message: "結合には 2 件以上の Chunk が必要です。",
      };
    }
    const indices = command.chunkIds.map((cid) =>
      document.chunks.findIndex((c) => c.id === cid),
    );
    if (indices.some((i) => i < 0)) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "対象の Chunk がありません。",
      };
    }
    const ordered = [...indices].sort((a, b) => a - b);
    for (let i = 1; i < ordered.length; i += 1) {
      if (ordered[i] !== ordered[i - 1]! + 1) {
        return {
          status: "rejected",
          code: "ChunksNotAdjacent",
          message: "隣り合う Chunk だけ結合できます。",
        };
      }
    }
    const targets = ordered.map((i) => document.chunks[i]!);
    const first = targets[0]!;
    const merged = {
      ...first,
      end: targets.at(-1)!.end,
    };
    const removeIds = command.chunkIds;
    const chunks = document.chunks.filter((c) => !removeIds.includes(c.id));
    chunks.splice(ordered[0]!, 0, merged);
    const segments = document.segments.map((s) => ({
      ...s,
      chunkIds: s.chunkIds
        .map((cid) => (removeIds.includes(cid) ? merged.id : cid))
        .filter((cid, i, arr) => arr.indexOf(cid) === i),
    }));
    const baseRevision = document.docRevision;
    mutators.pushHistory("Chunk 結合");
    mutators.setDocument({
      ...document,
      chunks,
      segments,
      docRevision: baseRevision + 1,
    });
    mutators.markDirty();
    mutators.emitAll([
      {
        type: "DocumentSnapshot",
        document: structuredClone(mutators.getDocument()),
      },
      mutators.undoEvent(),
      {
        type: "StatusChanged",
        status: structuredClone(mutators.getStatus()),
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "AssignSpeaker") {
    const document = mutators.getDocument();
    const stale = rejectStale(command.baseDocRevision, document.docRevision);
    if (stale) return stale;
    const segmentIds =
      command.target.kind === "segments"
        ? command.target.segmentIds
        : [command.target.at.segmentId];
    if (segmentIds.length === 0) {
      return {
        status: "rejected",
        code: "NoTargetSegment",
        message: "対象の Segment がありません。",
      };
    }
    const missing = segmentIds.filter(
      (sid) => !document.segments.some((s) => s.id === sid),
    );
    if (missing.length > 0) {
      return {
        status: "rejected",
        code: "NoTargetSegment",
        message: "対象の Segment がありません。",
      };
    }
    if (
      document.segments.some(
        (s) => segmentIds.includes(s.id) && s.locked,
      )
    ) {
      return {
        status: "rejected",
        code: "Locked",
        message: "再認識中のため操作できません。",
      };
    }
    const baseRevision = document.docRevision;
    const segments = document.segments.map((s) => {
      if (!segmentIds.includes(s.id)) return s;
      return {
        ...s,
        speakerSpans: s.speakerSpans.map((span) => ({
          ...span,
          speakerId: command.speakerId,
        })),
        editProtected: true,
      };
    });
    mutators.pushHistory("話者割当");
    mutators.setDocument({
      ...document,
      segments,
      docRevision: baseRevision + 1,
    });
    mutators.markDirty();
    mutators.emitAll([
      {
        type: "DocumentSnapshot",
        document: structuredClone(mutators.getDocument()),
      },
      mutators.undoEvent(),
      {
        type: "StatusChanged",
        status: structuredClone(mutators.getStatus()),
      },
    ]);
    return { status: "accepted" };
  }

  return null;
}
