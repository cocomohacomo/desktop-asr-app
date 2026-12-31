// Segment 分割・結合・話者割当の Mock（APP-04）。
import { extractedSegments, sharesChunkWithPrevious } from "../../app/bodyEditing.ts";
import { timelineBoundaries } from "../../app/timelineView.ts";
import type {
  ChunkView,
  Command,
  CommandResult,
  CoreEvent,
  DocumentView,
  SegmentView,
  StatusView,
  TextOp,
} from "@desktop-asr/contract";
import type { MarkedText } from "./textOps.ts";
import {
  applyMarkedOps,
  graphemes,
  insertedUnits,
  joinGraphemes,
  markedUnits,
  spliceUnits,
  startsField,
  unmarked,
} from "./textOps.ts";
import { id } from "./scenarios.ts";
import { handleSpeakerCommand } from "./speakerOps.ts";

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

/** TextOp が触る Segment の ID。 */
export function opSegmentIds(ops: readonly TextOp[]): Set<string> {
  return new Set(
    ops.flatMap((op) => {
      if (op.kind === "insert") return [op.at.segmentId];
      if (op.kind === "paragraphs") return [op.segmentId];
      return [op.range.start.segmentId, op.range.end.segmentId];
    }),
  );
}

/**
 * Segment をまたぐ 1 件の削除・置換（UX-04）。コアの text_edit と同じく、
 * 先頭 Segment の残りに入力を足し、間の Segment を消し、末尾 Segment の残りを残す。
 * 空になった Segment は消し、隣の Segment は自動で結合しない。
 */
function crossSegmentEdit(
  command: Extract<Command, { type: "CommitSegmentEdit" }>,
  mutators: EditMutators,
): CommandResult {
  const document = mutators.getDocument();
  const stale = rejectStale(command.baseDocRevision, document.docRevision);
  if (stale) return stale;
  if (mutators.getStatus().save.state === "saving") {
    return {
      status: "rejected",
      code: "Saving",
      message: "保存が終わるまで編集できません。",
    };
  }
  // 段落の始まりの差し替え（あれば）は、範囲の操作の前に送られる。
  const op = command.ops.at(-1);
  const marks = new Map<string, number[]>();
  for (const mark of command.ops.slice(0, -1)) {
    if (mark.kind === "paragraphs") marks.set(mark.segmentId, mark.starts);
  }
  if (command.ops.length !== marks.size + 1 || !op || op.kind === "insert" || op.kind === "paragraphs") {
    return {
      status: "rejected",
      code: "PendingEdit",
      message: "複数のセグメントへの編集は 1 つの範囲操作で送ってください。",
    };
  }
  const from = document.segments.findIndex(
    (s) => s.id === op.range.start.segmentId,
  );
  const to = document.segments.findIndex(
    (s) => s.id === op.range.end.segmentId,
  );
  if (from < 0 || to < from) {
    return {
      status: "rejected",
      code: "NoTargetSegment",
      message: "対象のセグメントがありません。",
    };
  }
  const targets = document.segments
    .slice(from, to + 1)
    .map((s) => (marks.has(s.id) ? { ...s, paragraphStarts: marks.get(s.id)! } : s));
  if (targets.some((s) => s.locked)) {
    return {
      status: "rejected",
      code: "Locked",
      message: "再認識中のため操作できません。",
    };
  }
  const first = markedUnits(targets[0]!.text, targets[0]!.paragraphStarts);
  const last = markedUnits(targets.at(-1)!.text, targets.at(-1)!.paragraphStarts);
  if (op.range.start.offset > first.length || op.range.end.offset > last.length) {
    return {
      status: "rejected",
      code: "InvariantViolation",
      message: "範囲が本文の外です。",
    };
  }
  const kept = spliceUnits(
    first,
    op.range.start.offset,
    first.length,
    op.kind === "replace" ? insertedUnits(op.text) : [],
  );
  const tail = last.slice(op.range.end.offset);
  // 消した範囲が段落の頭から始まり、入力も無ければ、残りの文字が頭を継ぐ。
  const lostHead =
    kept.length === op.range.start.offset &&
    (op.range.start.offset === 0
      ? Boolean(targets[0]!.paragraph)
      : Boolean(first[op.range.start.offset]?.start));
  const edited = (segment: SegmentView, { text, starts }: MarkedText): SegmentView => ({
    ...segment,
    text,
    paragraphStarts: startsField(starts),
    editProtected: true,
    autoReplaced: undefined,
    suggestions: [],
    speakerSpans: [
      {
        from: 0,
        to: graphemes(text).length,
        speakerId: segment.speakerSpans[0]?.speakerId ?? null,
      },
    ],
  });
  const insert: SegmentView[] = [];
  const rest = document.segments.slice(to + 1);
  if (kept.length > 0) insert.push(edited(targets[0]!, unmarked(kept)));
  if (tail.length > 0) {
    // 段落の境目ごと消したら前につながる。範囲の終わりが段落の境目なら、そのまま残る。
    const remaining = unmarked(tail);
    const start = op.range.end.offset > 0 && remaining.head;
    insert.push({
      ...edited(targets.at(-1)!, remaining),
      paragraph: lostHead || start ? true : undefined,
    });
  }
  const removeIds = targets.map((s) => s.id);
  if (lostHead && tail.length === 0 && rest[0] && !rest[0].paragraph) {
    removeIds.push(rest[0].id);
    rest[0] = { ...rest[0], paragraph: true };
    insert.push(rest.shift()!);
  }
  const baseRevision = document.docRevision;
  const afterId = from > 0 ? document.segments[from - 1]!.id : null;
  const segments = [
    ...document.segments.slice(0, from),
    ...insert,
    ...rest,
  ];
  mutators.pushHistory("本文編集");
  mutators.setDocument({ ...document, segments, docRevision: baseRevision + 1 });
  mutators.markDirty();
  mutators.emitAll([
    {
      type: "DocumentPatch",
      patch: {
        baseRevision,
        docRevision: baseRevision + 1,
        segmentBlocks: [
          { afterId, removeIds, insert },
        ],
      },
    },
    mutators.undoEvent(),
    { type: "StatusChanged", status: structuredClone(mutators.getStatus()) },
  ]);
  return { status: "accepted" };
}

function splitChunkAt(
  chunks: ChunkView[],
  at: number,
): { chunks: ChunkView[] } | null {
  const index = chunks.findIndex((chunk) => chunk.start < at && at < chunk.end);
  if (index < 0) return null;
  const chunk = chunks[index]!;
  const used = new Set(chunks.map((item) => item.id));
  let serial = chunks.length + 1;
  let rightId = id("c", serial);
  while (used.has(rightId)) {
    serial += 1;
    rightId = id("c", serial);
  }
  const next = [...chunks];
  next.splice(
    index,
    1,
    { ...chunk, end: at },
    { ...chunk, id: rightId, start: at },
  );
  return { chunks: next };
}

/** 発話を offset（書記素）で 2 つに分ける。コアと同じく両側に新しい ID を付ける。 */
/** 発話が掛かるチャンクを付け直す（変わらなければ同じもの）。 */
function withChunkIds(segment: SegmentView, chunks: readonly ChunkView[]): SegmentView {
  const next = chunks.filter((c) => c.start < segment.end && segment.start < c.end).map((c) => c.id);
  return next.join() === segment.chunkIds.join() ? segment : { ...segment, chunkIds: next };
}

function splitAt(
  document: DocumentView,
  segment: SegmentView,
  offset: number,
  mutators: EditMutators,
): { chunks: ChunkView[]; left: SegmentView; right: SegmentView } {
  const parts = graphemes(segment.text);
  const mid = Math.floor((segment.start + segment.end) / 2);
  // 話者の区間は分けた位置で切る（左右それぞれの位置に詰め直す）。
  const sliceSpans = (from: number, to: number) => {
    const out = segment.speakerSpans
      .map((span) => ({
        from: Math.max(span.from, from) - from,
        to: Math.min(span.to, to) - from,
        speakerId: span.speakerId,
      }))
      .filter((span) => span.to > span.from);
    return out.length > 0
      ? out
      : [{ from: 0, to: to - from, speakerId: segment.speakerSpans[0]?.speakerId ?? null }];
  };
  const chunks = splitChunkAt(document.chunks, mid)?.chunks ?? document.chunks;
  const chunkIdsFor = (start: number, end: number) =>
    chunks
      .filter((chunk) => chunk.start < end && start < chunk.end)
      .map((chunk) => chunk.id);
  const starts = segment.paragraphStarts ?? [];
  const half = { ...segment, suggestions: [], autoReplaced: undefined, editProtected: true };
  return {
    chunks,
    left: {
      ...half,
      id: newSegmentId(mutators),
      text: joinGraphemes(parts.slice(0, offset)),
      end: mid,
      chunkIds: chunkIdsFor(segment.start, mid),
      speakerSpans: sliceSpans(0, offset),
      paragraphStarts: startsField(starts.filter((at) => at < offset)),
    },
    right: {
      ...half,
      id: newSegmentId(mutators),
      text: joinGraphemes(parts.slice(offset)),
      start: mid,
      chunkIds: chunkIdsFor(mid, segment.end),
      speakerSpans: sliceSpans(offset, parts.length),
      heading: undefined,
      note: undefined,
      paragraph: starts.includes(offset) ? true : undefined,
      paragraphStarts: startsField(
        starts.filter((at) => at > offset).map((at) => at - offset),
      ),
    },
  };
}

function newSegmentId(mutators: EditMutators): string {
  const next = id("s", mutators.nextSegmentSerial());
  mutators.bumpSegmentSerial();
  return next;
}

export function withSpeaker(segment: SegmentView, speakerId: string | null): SegmentView {
  const to = graphemes(segment.text).length;
  return { ...segment, speakerSpans: [{ from: 0, to, speakerId }] };
}

/** 発話の並びを置き換えて、変わった範囲だけを更新として届ける。 */
function commitSegments(
  mutators: EditMutators,
  label: string,
  segments: SegmentView[],
  chunks?: ChunkView[],
): void {
  const document = mutators.getDocument();
  const before = document.segments;
  let head = 0;
  while (head < before.length && before[head] === segments[head]) head += 1;
  let tail = 0;
  while (
    tail < before.length - head &&
    tail < segments.length - head &&
    before[before.length - 1 - tail] === segments[segments.length - 1 - tail]
  ) {
    tail += 1;
  }
  const baseRevision = document.docRevision;
  const docRevision = baseRevision + 1;
  mutators.pushHistory(label);
  mutators.setDocument({
    ...document,
    chunks: chunks ?? document.chunks,
    segments,
    docRevision,
  });
  mutators.markDirty();
  mutators.emitAll([
    {
      type: "DocumentPatch",
      patch: {
        baseRevision,
        docRevision,
        ...(chunks
          ? { chunkBlock: { at: 0, remove: document.chunks.length, insert: chunks } }
          : {}),
        segmentBlocks: [
          {
            afterId: before[head - 1]?.id ?? null,
            removeIds: before.slice(head, before.length - tail).map((s) => s.id),
            insert: segments.slice(head, segments.length - tail),
          },
        ],
      },
    },
    mutators.undoEvent(),
    { type: "StatusChanged", status: structuredClone(mutators.getStatus()) },
  ]);
}

/** `range` の外の発話。掛かる発話は、外に残る文字だけにする（文字は等間隔とみなす）。 */
function outsideOf(document: DocumentView, range: { start: number; end: number }, mutators: EditMutators) {
  return document.segments
    .flatMap((s): SegmentView[] => {
      if (s.end <= range.start || range.end <= s.start) return [s];
      const letters = graphemes(s.text);
      const offsetAt = (at: number) => {
        const share = (at - s.start) / (s.end - s.start);
        return Math.round(Math.min(1, Math.max(0, share)) * letters.length);
      };
      const part = (id: string, from: number, to: number, start: number, end: number): SegmentView[] =>
        to > from && end > start
          ? [
              {
                ...s,
                id,
                start,
                end,
                text: letters.slice(from, to).join(""),
                speakerSpans: [{ from: 0, to: to - from, speakerId: s.speakerSpans[0]?.speakerId ?? null }],
                suggestions: [],
              },
            ]
          : [];
      const left = part(s.id, 0, offsetAt(range.start), s.start, range.start);
      const id = left.length > 0 ? newSegmentId(mutators) : s.id;
      return [...left, ...part(id, offsetAt(range.end), letters.length, range.end, s.end)];
    })
    .toSorted((a, b) => a.start - b.start);
}

/** `range` を空け（`text` があれば 1 つのチャンクにして入れ）、発話の残らない切れ端のチャンクを外す（コアと同じ）。 */
function commitCut(
  mutators: EditMutators,
  range: { start: number; end: number },
  outside: readonly SegmentView[],
  text: string | null,
  label: string,
) {
  const { start, end } = range;
  const chunkId = newSegmentId(mutators);
  const kept = mutators
    .getDocument()
    .chunks.flatMap((c): ChunkView[] => {
      if (c.end <= start || end <= c.start) return [c];
      const left = { ...c, end: start };
      const right = { ...c, start: end };
      const both = left.end > left.start && right.end > right.start;
      return [left, both ? { ...right, id: newSegmentId(mutators) } : right].filter(
        (side) => side.end > side.start && outside.some((s) => s.start < side.end && side.start < s.end),
      );
    });
  const chunks = (
    text === null
      ? kept
      : [
          ...kept,
          { id: chunkId, start, end, state: "recognized", representativeSpeaker: { kind: "unknown" } } as ChunkView,
        ]
  ).toSorted((a, b) => a.start - b.start);
  const segments = outside.map((s) => withChunkIds(s, chunks));
  if (text !== null) {
    const at = segments.findIndex((s) => s.start >= end);
    segments.splice(at < 0 ? segments.length : at, 0, {
      id: newSegmentId(mutators),
      chunkIds: [chunkId],
      text,
      start,
      end,
      speakerSpans: [{ from: 0, to: graphemes(text).length, speakerId: null }],
      timePrecision: "segment",
      language: null,
      suggestions: [],
      locked: false,
      editProtected: true,
    });
  }
  commitSegments(mutators, label, segments, chunks);
}

/** 認識の終わった範囲を、`text` の 1 つのチャンクに差し替える。 */
export function commitRecut(mutators: EditMutators, range: { start: number; end: number }, text: string) {
  commitCut(mutators, range, outsideOf(mutators.getDocument(), range, mutators), text, "範囲を切り出して再認識");
}

export function handleEditCommand(
  command: Command,
  mutators: EditMutators,
): CommandResult | null {
  const speakerResult = handleSpeakerCommand(command, mutators);
  if (speakerResult) return speakerResult;
  if (
    command.type === "CommitSegmentEdit" &&
    opSegmentIds(command.ops).size > 1
  ) {
    return crossSegmentEdit(command, mutators);
  }
  if (command.type === "SplitSegment" || command.type === "BreakParagraph") {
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
        message: "対象のセグメントがありません。",
      };
    }
    if (segment.locked) {
      return {
        status: "rejected",
        code: "Locked",
        message: "再認識中のため操作できません。",
      };
    }
    const breaks = command.type === "BreakParagraph";
    const speakers = breaks ? command.speakers : undefined;
    const offset = command.at.offset;
    let chunks = document.chunks;
    let parts: SegmentView[];
    if (breaks && offset === 0) {
      // 前の発話と同じチャンクなら、発話の始まりで分ける。
      if (sharesChunkWithPrevious(document.segments, index)) {
        chunks = splitChunkAt(chunks, segment.start)?.chunks ?? chunks;
      }
      parts = [segment];
    } else {
      const length = graphemes(segment.text).length;
      if (offset <= 0 || offset >= length) {
        return {
          status: "rejected",
          code: "SplitAtEdge",
          message: "セグメントの端では分割できません。",
        };
      }
      const split = splitAt(document, segment, offset, mutators);
      chunks = split.chunks;
      parts = [split.left, split.right];
      if (speakers) parts[0] = withSpeaker(split.left, speakers.before);
    }
    const after = parts.length - 1;
    parts[after] = speakers
      ? withSpeaker(parts[after]!, speakers.after)
      : breaks
        ? { ...parts[after]!, paragraph: true }
        : parts[after]!;
    const following = new Set(speakers?.following ?? []);
    const segments = document.segments.flatMap((s, i) =>
      i === index
        ? parts
        : following.has(s.id)
          ? [withSpeaker(s, speakers!.after)]
          : [s],
    );
    commitSegments(
      mutators,
      breaks ? "改段落" : "セグメント分割",
      chunks === document.chunks ? segments : segments.map((s) => withChunkIds(s, chunks)),
      chunks,
    );
    return { status: "accepted" };
  }

  if (command.type === "CreateChunk" && command.text !== null) {
    const document = mutators.getDocument();
    const stale = rejectStale(command.baseDocRevision, document.docRevision);
    if (stale) return stale;
    const [start, end, text] = [command.from, command.to, command.text.trim()];
    const within = (s: { start: number; end: number }) => s.start < end && start < s.end;
    if (!text || end <= start || document.segments.some(within)) {
      return {
        status: "rejected",
        code: "NoValidTime",
        message: "文字のある所には、新しいチャンクを作れません。",
      };
    }
    commitCut(mutators, { start, end }, document.segments, text, "新しいチャンクを作る");
    return { status: "accepted" };
  }

  if (command.type === "ClearRange") {
    const document = mutators.getDocument();
    const stale = rejectStale(command.baseDocRevision, document.docRevision);
    if (stale) return stale;
    const range = { start: command.from, end: command.to };
    const segments = outsideOf(document, range, mutators);
    const lengthOf = (all: readonly SegmentView[]) => all.reduce((n, s) => n + graphemes(s.text).length, 0);
    if (lengthOf(segments) === lengthOf(document.segments)) {
      return { status: "rejected", code: "NoValidTime", message: "選んだ範囲に文字がありません。" };
    }
    commitCut(mutators, range, segments, null, "範囲の文字を消す");
    return { status: "accepted" };
  }

  if (command.type === "ExtractChunk") {
    const document = mutators.getDocument();
    const stale = rejectStale(command.baseDocRevision, document.docRevision);
    if (stale) return stale;
    const { from, to } = command;
    const extracted = extractedSegments(document, { start: from, end: to });
    if (!extracted) return null;
    // 後ろの端から分ける（前の発話の位置が変わらない）。
    let { segments, chunks } = document;
    const rest = segments.map((s) => s.id);
    for (const point of [to, from]) {
      const index = rest.indexOf(point.segmentId);
      const segment = segments[index]!;
      if (point.offset === 0 || point.offset === graphemes(segment.text).length) continue;
      const split = splitAt({ ...document, chunks }, segment, point.offset, mutators);
      chunks = split.chunks;
      segments = segments.toSpliced(index, 1, split.left, split.right);
    }
    // またがるチャンクは、選んだ発話ごと 1 つにする。
    const chosen = segments.slice(extracted.index, extracted.index + extracted.count);
    const [start, end] = [chosen[0]!.start, chosen.at(-1)!.end];
    const joins = (c: ChunkView) => c.start < end && start < c.end;
    const joined = chunks.filter(joins);
    if (joined.length > 1) {
      const chunk = { ...joined[0]!, end: joined.at(-1)!.end };
      chunks = chunks.filter((c) => c === joined[0] || !joins(c)).map((c) => (c === joined[0] ? chunk : c));
      const text = chosen.map((s) => s.text).join("");
      const merged: SegmentView = {
        ...chosen[0]!,
        id: newSegmentId(mutators),
        text,
        end,
        speakerSpans: [
          { from: 0, to: graphemes(text).length, speakerId: chosen[0]!.speakerSpans[0]?.speakerId ?? null },
        ],
        suggestions: [],
      };
      segments = segments.toSpliced(extracted.index, chosen.length, merged);
    }
    commitSegments(
      mutators,
      "1つのチャンクに切り出し・再認識",
      segments.map((s) => withChunkIds(s, chunks)),
      chunks,
    );
    return { status: "accepted" };
  }

  if (command.type === "JoinParagraph") {
    const document = mutators.getDocument();
    const stale = rejectStale(command.baseDocRevision, document.docRevision);
    if (stale) return stale;
    const targets = new Set(command.segmentIds);
    const first = command.segmentIds[0];
    commitSegments(
      mutators,
      "段落をつなげる",
      document.segments.map((s) => {
        if (!targets.has(s.id)) return s;
        const next = withSpeaker(s, command.speakerId);
        return s.id === first ? { ...next, paragraph: undefined } : next;
      }),
    );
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
        message: "結合には 2 件以上のセグメントが必要です。",
      };
    }
    const indices = command.segmentIds.map((sid) =>
      document.segments.findIndex((s) => s.id === sid),
    );
    if (indices.some((i) => i < 0)) {
      return {
        status: "rejected",
        code: "NoTargetSegment",
        message: "対象のセグメントがありません。",
      };
    }
    const ordered = [...indices].sort((a, b) => a - b);
    for (let i = 1; i < ordered.length; i += 1) {
      if (ordered[i] !== ordered[i - 1]! + 1) {
        return {
          status: "rejected",
          code: "MergeNotAdjacent",
          message: "隣り合うセグメントだけ結合できます。",
        };
      }
    }
    const targets = ordered.map((i) => document.segments[i]!);
    const earliest = [...targets].sort((a, b) => a.start - b.start)[0]!;
    const inheritedSpeaker = earliest.speakerSpans[0]?.speakerId ?? null;
    if (targets.some((s) => s.locked)) {
      return {
        status: "rejected",
        code: "Locked",
        message: "再認識中のため操作できません。",
      };
    }
    const first = targets[0]!;
    const text = targets.map((s) => s.text).join("");
    let length = 0;
    const starts = targets.flatMap((s) => {
      const from = length;
      length += graphemes(s.text).length;
      return (s.paragraphStarts ?? []).map((at) => from + at);
    });
    const merged: SegmentView = {
      ...first,
      id: newSegmentId(mutators),
      text,
      paragraphStarts: startsField(starts),
      end: targets.at(-1)!.end,
      chunkIds: [...new Set(targets.flatMap((s) => s.chunkIds))],
      speakerSpans: [
        {
          from: 0,
          to: graphemes(text).length,
          speakerId: inheritedSpeaker,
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
    mutators.pushHistory("セグメント結合");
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

  if (command.type === "MoveSegmentBoundary") {
    const document = mutators.getDocument();
    const stale = rejectStale(command.baseDocRevision, document.docRevision);
    if (stale) return stale;
    // コアと同じ条件（timelineBoundaries と同じ判定）で、前の終わりと後の始まりだけを変える。
    const boundary = timelineBoundaries(document.chunks, document.segments).find(
      (b) => b.kind === "segment" && b.id === command.segmentId,
    );
    if (!boundary) {
      return {
        status: "rejected",
        code: "SegmentsNotAdjacent",
        message: "同じチャンクで続くセグメントのあいだではないため、境界を動かせません。",
      };
    }
    if (command.to <= boundary.min || command.to >= boundary.max) {
      return {
        status: "rejected",
        code: "NoValidTime",
        message: "境界は前のセグメントの始まりと後のセグメントの終わりの間に置いてください。",
      };
    }
    const index = document.segments.findIndex((s) => s.id === command.segmentId);
    const before = document.segments[index]!;
    const after = document.segments[index + 1]!;
    const moved = [
      { ...before, end: command.to },
      { ...after, start: command.to },
    ];
    const segments = [...document.segments];
    segments.splice(index, 2, ...moved);
    const baseRevision = document.docRevision;
    mutators.pushHistory("セグメント境界の移動");
    mutators.setDocument({ ...document, segments, docRevision: baseRevision + 1 });
    mutators.markDirty();
    mutators.emitAll([
      {
        type: "DocumentPatch",
        patch: {
          baseRevision,
          docRevision: baseRevision + 1,
          segmentBlocks: [
            {
              afterId: document.segments[index - 1]?.id ?? null,
              removeIds: [before.id, after.id],
              insert: structuredClone(moved),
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
        message: "結合には 2 件以上のチャンクが必要です。",
      };
    }
    const indices = command.chunkIds.map((cid) =>
      document.chunks.findIndex((c) => c.id === cid),
    );
    if (indices.some((i) => i < 0)) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "対象のチャンクがありません。",
      };
    }
    const ordered = [...indices].sort((a, b) => a - b);
    for (let i = 1; i < ordered.length; i += 1) {
      if (ordered[i] !== ordered[i - 1]! + 1) {
        return {
          status: "rejected",
          code: "ChunksNotAdjacent",
          message: "隣り合うチャンクだけ結合できます。",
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
    mutators.pushHistory("チャンク結合");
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
        message: "対象のセグメントがありません。",
      };
    }
    const missing = segmentIds.filter(
      (sid) => !document.segments.some((s) => s.id === sid),
    );
    if (missing.length > 0) {
      return {
        status: "rejected",
        code: "NoTargetSegment",
        message: "対象のセグメントがありません。",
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

  if (command.type === "ReplaceInSegments") {
    const document = mutators.getDocument();
    const stale = rejectStale(command.baseDocRevision, document.docRevision);
    if (stale) return stale;
    if (mutators.getStatus().save.state === "saving") {
      return { status: "rejected", code: "Saving", message: "保存が終わるまで編集できません。" };
    }
    const bySegment = new Map<string, typeof command.ops>();
    for (const op of command.ops) {
      if (op.kind === "insert" || op.kind === "paragraphs" || op.range.start.segmentId !== op.range.end.segmentId) {
        return { status: "rejected", code: "InvariantViolation", message: "置換はセグメントの中の範囲で指定してください。" };
      }
      const list = bySegment.get(op.range.start.segmentId) ?? [];
      list.push(op);
      bySegment.set(op.range.start.segmentId, list);
    }
    const segments = [];
    for (const segment of document.segments) {
      const ops = bySegment.get(segment.id);
      if (!ops) {
        segments.push(segment);
        continue;
      }
      if (segment.locked) {
        return { status: "rejected", code: "Locked", message: "再認識中のため操作できません。" };
      }
      const next = applyMarkedOps(segment.text, segment.paragraphStarts, segment.id, ops);
      if (next === null) {
        return { status: "rejected", code: "InvariantViolation", message: "置換の範囲が本文と合いません。" };
      }
      const { text } = next;
      if (text.trim() === "") continue;
      const speakerId = segment.speakerSpans[0]?.speakerId ?? null;
      segments.push({
        ...segment,
        text,
        paragraph: segment.paragraph || next.head ? true : undefined,
        paragraphStarts: startsField(next.starts),
        editProtected: true,
        autoReplaced: undefined,
        suggestions: [],
        speakerSpans: [{ from: 0, to: graphemes(text).length, speakerId }],
      });
    }
    if (bySegment.size === 0) return { status: "accepted" };
    if ([...bySegment.keys()].some((sid) => !document.segments.some((s) => s.id === sid))) {
      return { status: "rejected", code: "NoTargetSegment", message: "対象のセグメントがありません。" };
    }
    mutators.pushHistory("置換");
    mutators.setDocument({ ...document, segments, docRevision: document.docRevision + 1 });
    mutators.markDirty();
    mutators.emitAll([
      { type: "DocumentSnapshot", document: structuredClone(mutators.getDocument()) },
      mutators.undoEvent(),
      { type: "StatusChanged", status: structuredClone(mutators.getStatus()) },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "SetSegmentsReviewed" || command.type === "SetSegmentNote") {
    const document = mutators.getDocument();
    const stale = rejectStale(command.baseDocRevision, document.docRevision);
    if (stale) return stale;
    const ids =
      command.type === "SetSegmentsReviewed" ? command.segmentIds : [command.segmentId];
    if (ids.some((sid) => !document.segments.some((s) => s.id === sid))) {
      return { status: "rejected", code: "InvariantViolation", message: "セグメントがありません。" };
    }
    if (document.segments.some((s) => ids.includes(s.id) && s.locked)) {
      return { status: "rejected", code: "Locked", message: "再認識中のため操作できません。" };
    }
    let heading: string | undefined;
    let note: string | undefined;
    if (command.type === "SetSegmentNote") {
      heading = command.heading?.trim() || undefined;
      note = command.note?.trim() || undefined;
      if (heading && (/[\r\n]/.test(heading) || [...heading].length > 120)) {
        return { status: "rejected", code: "InvalidSetting", message: "見出しは改行なしで 120 文字までです。" };
      }
      if (note && [...note].length > 2000) {
        return { status: "rejected", code: "InvalidSetting", message: "メモは 2000 文字までです。" };
      }
    }
    const segments = document.segments.map((s) => {
      if (!ids.includes(s.id)) return s;
      if (command.type === "SetSegmentsReviewed") {
        const next: typeof s = { ...s, reviewed: command.reviewed };
        if (!command.reviewed) delete next.reviewed;
        return next;
      }
      const next: typeof s = { ...s, heading, note };
      if (!heading) delete next.heading;
      if (!note) delete next.note;
      return next;
    });
    mutators.pushHistory(
      command.type === "SetSegmentNote"
        ? "見出し・メモ"
        : command.reviewed
          ? "校正済みにする"
          : "校正済みを外す",
    );
    mutators.setDocument({ ...document, segments, docRevision: document.docRevision + 1 });
    mutators.markDirty();
    mutators.emitAll([
      { type: "DocumentSnapshot", document: structuredClone(mutators.getDocument()) },
      mutators.undoEvent(),
      { type: "StatusChanged", status: structuredClone(mutators.getStatus()) },
    ]);
    return { status: "accepted" };
  }

  return null;
}
