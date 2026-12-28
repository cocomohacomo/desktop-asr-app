import type {
  BreakSpeakers,
  Command,
  CommandResult,
  DocumentView,
  SegmentView,
  TextPos,
} from "@desktop-asr/contract";
import type { RefObject } from "react";
import { changedPoint } from "./changedPoint.ts";
import {
  pointFromDom,
  segmentsInSpan,
  selectionPoints,
  selectionSpan,
  spanEditOps,
  type BodySpan,
  type SegmentPoint,
} from "./documentSelection.ts";
import { paragraphOf, segmentSpeakerKey } from "./paragraphs.ts";
import { paragraphTail, planParagraphBreak, planSplitSpeakers } from "./splitSpeakers.ts";
import { graphemeLength, graphemeOffsetFromCodeUnit, graphemeSlice, textLines } from "./textOffsets.ts";
import { rememberCaret, takeCaret, type UndoCaret } from "./undoCarets.ts";
import type { StartedSpan, WithCaret } from "./useCaretOperation.ts";
import type { CrossSelection } from "./useCrossSelection.ts";
import type { DocumentUpdates } from "./useDocumentUpdates.ts";

/** 本文の操作に要るもの（描画ごとに作り直す）。 */
export interface BodyEditContext {
  document: DocumentView | null;
  names: ReadonlyMap<string, string>;
  readOnly: boolean;
  bodyRef: RefObject<HTMLElement | null>;
  crossSelection: CrossSelection;
  updates: DocumentUpdates;
  /** 文書の操作の結果を待っている（重ねて操作しない）。 */
  holding: RefObject<boolean>;
  withCaret: WithCaret;
  /** 打った文字をすべて文書に入れる。断られたら false。 */
  flushDrafts: () => Promise<boolean>;
  send: (command: Command) => Promise<CommandResult>;
  /** Enter などで分けた発話と、分けた所（UTF-16）。元に戻す・やり直しでキャレットを置く。 */
  splits: RefObject<Map<string, number>>;
  /** 境界の移動・再認識の前の選択。元に戻したら、そこへ戻す。 */
  undoCarets: RefObject<UndoCaret[]>;
  /** 本文を書き換える直前。 */
  onEdit: () => void;
}

export type HistoryDirection = "undo" | "redo";

/** 分けた後ろ側の発話（ID は新しくなる）。 */
export function rightOf(
  before: Pick<DocumentView, "segments">,
  after: Pick<DocumentView, "segments"> | null,
  text: string,
  index: number,
): SegmentView | undefined {
  const known = new Set(before.segments.map((s) => s.id));
  return (
    after?.segments.find((s) => !known.has(s.id) && s.text === text) ??
    after?.segments[index + 1]
  );
}

/**
 * 範囲の再認識で 1 つに結合する発話。1 文字も入っていない両端の発話は除く。
 * 発話かチャンクが 1 つなら空（結合しない）。
 */
export function joinedByRecognition(
  doc: Pick<DocumentView, "segments">,
  { start, end }: BodySpan,
): SegmentView[] {
  const ids = new Set(segmentsInSpan(doc.segments, { start, end }));
  const chosen = doc.segments.filter(
    (s) =>
      ids.has(s.id) &&
      !(s.id === end.segmentId && end.offset === 0) &&
      !(s.id === start.segmentId && start.offset === graphemeLength(s.text)),
  );
  const chunks = new Set(chosen.flatMap((s) => s.chunkIds));
  return chosen.length > 1 && chunks.size > 1 ? chosen : [];
}

/** 選んだ範囲の再認識のしかた。 */
export type SelectionRecognition =
  /** 選択を 1 つのチャンクに切り出す（またがるチャンクは結合する）。 */
  | "chunk"
  /** 発話とチャンクが 2 つ以上なら丸ごと 1 つに結合し、そうでなければ `text`。 */
  | "join"
  /** 区切りを変えず、選んだ文字だけ。 */
  | "text";

/**
 * 選択を切り出すと、切り出した後の文書で何番目から何件の発話になるか（結合する前）。
 * 選択がすでに 1 つのチャンクなら null（区切りは変わらない）。
 */
export function extractedSegments(
  doc: Pick<DocumentView, "segments">,
  { start, end }: BodySpan,
): { index: number; count: number } | null {
  const { segments } = doc;
  let first = segments.findIndex((s) => s.id === start.segmentId);
  let last = segments.findIndex((s) => s.id === end.segmentId);
  if (first < 0 || last < 0) return null;
  let from = start.offset;
  if (from === graphemeLength(segments[first]!.text)) [first, from] = [first + 1, 0];
  const endsBefore = end.offset === 0;
  if (endsBefore) last -= 1;
  const inside = segments.slice(first, last + 1);
  if (inside.length === 0) return null;
  const cut = !endsBefore && end.offset < graphemeLength(segments[last]!.text);
  const chunks = new Set(inside.flatMap((s) => s.chunkIds));
  const shared = segments.some(
    (s, i) => (i < first || i > last) && s.chunkIds.some((id) => chunks.has(id)),
  );
  if (from === 0 && !cut && !shared && chunks.size < 2) return null;
  return { index: from > 0 ? first + 1 : first, count: inside.length };
}

/** index の発話が、前の発話と同じチャンクに入っているか（段落の境目でも、チャンクは分けられる）。 */
export function sharesChunkWithPrevious(
  segments: readonly Pick<SegmentView, "chunkIds">[],
  index: number,
): boolean {
  const before = segments[index - 1];
  return Boolean(before && segments[index]?.chunkIds.some((id) => before.chunkIds.includes(id)));
}

/** キャレットの位置の、空の範囲。 */
function caretSpan(segments: readonly SegmentView[], point: SegmentPoint): BodySpan | null {
  const text = segments.find((s) => s.id === point.segmentId)?.text ?? "";
  const offset = graphemeOffsetFromCodeUnit(text, point.codeUnit);
  if (offset === null) return null;
  const at = { segmentId: point.segmentId, offset };
  return { start: at, end: at, startAfter: point.after, endAfter: point.after };
}

/** 選択の書き換え・改段落・元に戻す。どれも文書へ送り、結果の所へキャレットを置く。 */
export function bodyEditing({
  document,
  names,
  readOnly,
  bodyRef,
  crossSelection,
  updates: { docRef, waitDocument, waitChanged },
  holding,
  withCaret,
  flushDrafts,
  send,
  splits,
  undoCarets,
  onEdit,
}: BodyEditContext) {
  /**
   * 選択を text に置き換える（空なら消す。複数行なら行ごとの段落）。選択が無ければキャレットへ入れる。
   * started は変換を始めたときの範囲と版。
   */
  const editSelection = (
    text: string,
    started?: StartedSpan | null,
    then?: () => void,
  ) => {
    if (!document || readOnly) return;
    const points = started ? null : selectionPoints();
    if (!started && !points) return;
    const line = textLines(text).join("");
    void withCaret(async () => {
      if (!(await flushDrafts())) return null;
      const doc = docRef.current;
      const range =
        started?.span ??
        (doc && points
          ? (selectionSpan(doc.segments, points.anchor, points.focus) ??
            caretSpan(doc.segments, points.focus))
          : null);
      if (!doc || !range) return null;
      const ids = segmentsInSpan(doc.segments, range);
      const inside = new Set(ids);
      if (doc.segments.some((s) => inside.has(s.id) && s.locked)) return null;
      const first = doc.segments.find((s) => s.id === range.start.segmentId);
      const at = graphemeSlice(first?.text ?? "", 0, range.start.offset).length;
      const start = doc.segments.findIndex((s) => s.id === range.start.segmentId);
      const next = doc.segments[start + ids.length]?.id;
      const previous = doc.segments[start - 1];
      // 版が進んでいたら、段落の始まりの位置は合わせられないので、範囲だけを送る。
      const current = !started || started.revision === doc.docRevision;
      const ops = spanEditOps(current ? doc.segments : [], range, text);
      if (ops.length === 0) return null;
      onEdit();
      const result = await send({
        type: "CommitSegmentEdit",
        // 範囲を取った時点の版（IME の変換中に届いた更新の上に、ずれた位置で書かない, S3-002）。
        // コアはこの版に対して編集し、最新の文書へ重ねる（重ならなければ拒否する）。
        baseDocRevision: started?.revision ?? doc.docRevision,
        ops,
      });
      if (result.status === "rejected") return null;
      const after = await waitChanged(doc, ids);
      const has = (id: string | undefined) =>
        id !== undefined && Boolean(after?.segments.some((s) => s.id === id));
      if (has(range.start.segmentId)) {
        return { segmentId: range.start.segmentId, codeUnit: at + line.length, after: line === "" && range.startAfter };
      }
      // 先頭の発話ごと消えたら、続きの先頭（無ければ前の終わり）へ。
      if (has(range.end.segmentId)) {
        return { segmentId: range.end.segmentId, codeUnit: line.length };
      }
      if (has(next)) return { segmentId: next!, codeUnit: 0 };
      return previous ? { segmentId: previous.id, codeUnit: previous.text.length } : null;
    }).then(then);
  };

  /** キャレットのある発話と位置（入力は文書に入れてから数える）。発話が消えた・編集できないなら null。 */
  const caretInDocument = async (point: SegmentPoint) => {
    const before = docRef.current;
    if (!before || !(await flushDrafts())) return null;
    const doc = docRef.current;
    const index = doc?.segments.findIndex((s) => s.id === point.segmentId) ?? -1;
    if (doc && index >= 0) {
      const segment = doc.segments[index]!;
      const offset = graphemeOffsetFromCodeUnit(segment.text, point.codeUnit);
      if (segment.locked || offset === null) return null;
      return { doc, index, segment, offset, length: graphemeLength(segment.text) };
    }
    return null;
  };

  /** Enter: 話者はそのままで改段落する。範囲があれば消してから。 */
  const breakAtCaret = (typed = "") => {
    if (readOnly || holding.current) return;
    if (crossSelection.isCross()) {
      editSelection("", null, () => breakAtCaret(typed));
      return;
    }
    if (window.getSelection()?.isCollapsed === false) {
      window.document.execCommand("delete");
    }
    const point = selectionPoints()?.focus;
    if (!point) return;
    void withCaret(async () => {
      const at = await caretInDocument(point);
      if (!at) return null;
      const { doc, segment, offset, length } = at;
      const stay = { segmentId: segment.id, codeUnit: point.codeUnit };
      const { all, index, paragraph } = paragraphOf(doc, segment.id, names);
      const place = paragraph?.segments.findIndex((s) => s.id === segment.id) ?? 0;
      if (segment.paragraphStarts?.includes(offset)) {
        // もう段落の境目: 段落の終わりなら次の段落へ移るだけ。
        return { ...stay, after: true };
      }
      if (offset > 0 && offset < length) {
        const result = await send({
          type: "BreakParagraph",
          baseDocRevision: doc.docRevision,
          at: { segmentId: segment.id, offset },
        });
        if (result.status === "rejected") return null;
        const after = await waitChanged(doc, [segment.id]);
        // 時刻が無く発話を分けられない位置では、同じ発話の途中から新しい段落になる。
        if (after?.segments.some((s) => s.id === segment.id)) return { ...stay, after: true };
        splits.current.set(segment.id, point.codeUnit);
        const right = rightOf(doc, after, segment.text.slice(point.codeUnit), at.index);
        return right ? { segmentId: right.id, codeUnit: 0 } : null;
      }
      // 発話の境目なら、後ろの発話から新しい段落。段落の終わりなら次の段落へ移るだけ。
      // もう段落の境目でも、前後が同じチャンクなら、チャンクを分ける。
      const next =
        offset === 0 ? segment : (paragraph?.segments[place + 1] ?? all[index + 1]?.segments[0]);
      if (!next) return stay;
      const boundary = next === paragraph?.segments[0] || !paragraph?.segments.includes(next);
      if (next.locked || (boundary && !sharesChunkWithPrevious(doc.segments, doc.segments.indexOf(next)))) {
        return offset === 0 ? stay : { segmentId: next.id, codeUnit: 0 };
      }
      const result = await send({
        type: "BreakParagraph",
        baseDocRevision: doc.docRevision,
        at: { segmentId: next.id, offset: 0 },
      });
      if (result.status === "rejected") return null;
      await waitChanged(doc, [next.id]);
      return { segmentId: next.id, codeUnit: 0 };
    }, typed);
  };

  /** Shift+Enter: 改段落して、後ろを別の話者（見当）にする。名前欄を開いてすぐ直せるようにする。 */
  const splitAtCaret = () => {
    if (readOnly || holding.current) return;
    const point = selectionPoints()?.focus;
    if (!point) return;
    void withCaret(async () => {
      const at = await caretInDocument(point);
      if (!at) return null;
      const { doc, index, segment, offset, length } = at;
      const speakerIds = doc.speakers.map((speaker) => speaker.id);
      const breakAt = (position: TextPos, speakers: BreakSpeakers | undefined) =>
        send({
          type: "BreakParagraph",
          baseDocRevision: doc.docRevision,
          at: position,
          ...(speakers ? { speakers } : {}),
        });
      const done = (target: SegmentView | undefined, guessed: boolean, revision: number) =>
        target
          ? {
              segmentId: target.id,
              codeUnit: 0,
              ...(guessed ? { nameEdit: { segmentId: target.id, revision, back: point } } : {}),
            }
          : null;
      if (offset > 0 && offset < length) {
        // 複数話者の発話は、左右それぞれの話者に分ける。
        const plan = planSplitSpeakers(doc.segments, index, offset, length, speakerIds);
        const result = await breakAt(
          { segmentId: segment.id, offset },
          plan
            ? {
                before: plan.left,
                after: plan.right,
                // 同じ話者の段落を区切ったら、段落の残りも新しい段落へ移す。
                following: plan.guessed ? paragraphTail(doc.segments, index) : [],
              }
            : undefined,
        );
        if (result.status === "rejected") return null;
        const after = await waitChanged(doc, [segment.id]);
        splits.current.set(segment.id, point.codeUnit);
        const right = rightOf(doc, after, segment.text.slice(point.codeUnit), index);
        return done(right, Boolean(plan?.guessed), after?.docRevision ?? 0);
      }
      // 先頭・末尾では発話は分けず、その境目で段落を区切る（末尾なら次の発話から新しい段落）。
      const target = doc.segments[offset === 0 ? index : index + 1];
      const before = doc.segments[offset === 0 ? index - 1 : index];
      if (!target || !before || target.locked) return null;
      const place = doc.segments.indexOf(target);
      // もう別の話者なら、前後が同じチャンクのときだけチャンクを分ける。
      if (
        segmentSpeakerKey(before) !== segmentSpeakerKey(target) &&
        !sharesChunkWithPrevious(doc.segments, place)
      ) {
        return { segmentId: target.id, codeUnit: 0 };
      }
      const plan = planParagraphBreak(doc.segments, place, speakerIds);
      const result = await breakAt(
        { segmentId: target.id, offset: 0 },
        plan
          ? { before: null, after: plan.speaker, following: plan.targets.slice(1) }
          : undefined,
      );
      if (result.status === "rejected") return null;
      const after = await waitChanged(doc, [target.id]);
      return done(target, plan !== null, after?.docRevision ?? 0);
    });
  };

  /** 元に戻す・やり直し。打っている途中の文字を先に文書へ入れ、変わった所へキャレットを移す。 */
  const runHistory = (direction: HistoryDirection, back?: SegmentPoint) => {
    const caret = selectionPoints()?.focus;
    // 文書の履歴へ移ったら、やり直しもブラウザではなく文書に任せる。
    for (const el of bodyRef.current?.querySelectorAll<HTMLElement>("[data-redoable]") ?? []) {
      delete el.dataset.redoable;
    }
    void withCaret(async () => {
      if (!(await flushDrafts())) return null;
      const before = docRef.current;
      const result = await send({
        type: direction === "undo" ? "Undo" : "Redo",
      });
      if (!before || result.status === "rejected") return null;
      const after = await waitDocument((doc) => doc.docRevision !== before.docRevision);
      if (back) return back;
      const selection = after && takeCaret(undoCarets.current, after.segments);
      if (selection) return { ...selection.focus, selection, center: true };
      const point = after && changedPoint(before.segments, after.segments, splits.current);
      // 話者や印だけが変わったときは、その発話の中のキャレットを動かさない。
      if (!point || (!point.textChanged && point.segmentId === caret?.segmentId)) return null;
      return { ...point, center: true };
    });
  };

  /** キャレット（範囲選択ならその始まり）の、打った文字を文書に入れた後の位置。本文に無ければ null。 */
  const caretPosition = async (): Promise<TextPos | null> => {
    const points = selectionPoints();
    if (!points) return null;
    const range = window.getSelection()!.getRangeAt(0);
    const start = pointFromDom(range.startContainer, range.startOffset) ?? points.focus;
    const at = await caretInDocument(start);
    return at && { segmentId: at.segment.id, offset: at.offset };
  };

  /**
   * 選んだ範囲を認識し直す（しかたは `SelectionRecognition`）。キャレットは選択の始まりに残す。
   */
  const reRecognizeSelection = (mode: SelectionRecognition): boolean => {
    const points = selectionPoints();
    if (!points || window.getSelection()?.isCollapsed !== false) return false;
    if (readOnly) return true;
    void withCaret(async () => {
      if (!(await flushDrafts())) return null;
      const doc = docRef.current;
      const span = doc && selectionSpan(doc.segments, points.anchor, points.focus);
      if (!doc || !span) return null;
      const extracted = mode === "chunk" ? extractedSegments(doc, span) : null;
      if (extracted !== null) {
        const result = await send({
          type: "ExtractChunk",
          baseDocRevision: doc.docRevision,
          from: span.start,
          to: span.end,
        });
        if (result.status === "rejected") return null;
        rememberCaret(undoCarets.current, { segments: doc.segments, selection: points });
        const after = await waitChanged(doc, segmentsInSpan(doc.segments, span));
        const target = after?.segments[extracted.index];
        // 発話の境目で切り出したら、発話はそのままなので選択も残る。
        if (!target || doc.segments.some((s) => s.id === target.id)) return null;
        return { segmentId: target.id, codeUnit: 0 };
      }
      const joined = mode === "join" ? joinedByRecognition(doc, span) : [];
      if (joined.length > 0) {
        const index = doc.segments.indexOf(joined[0]!);
        const result = await send({
          type: "JoinIntoChunk",
          baseDocRevision: doc.docRevision,
          segmentIds: joined.map((s) => s.id),
        });
        if (result.status === "rejected") return null;
        rememberCaret(undoCarets.current, { segments: doc.segments, selection: points });
        const merged = (await waitChanged(doc, joined.map((s) => s.id)))?.segments[index];
        // 選んだ範囲の始まりへ。結果が届いても、文字の並びに合わせて残る。
        const at = graphemeSlice(joined[0]!.text, 0, span.start.offset).length;
        const codeUnit = joined[0]!.id === span.start.segmentId ? at : 0;
        return merged ? { segmentId: merged.id, codeUnit } : null;
      }
      const result = await send({
        type: "ReRecognizeSelection",
        baseDocRevision: doc.docRevision,
        from: span.start,
        to: span.end,
      });
      if (result.status !== "rejected") {
        rememberCaret(undoCarets.current, { segments: doc.segments, selection: points });
      }
      return null;
    });
    return true;
  };

  return {
    caretPosition,
    editSelection,
    breakAtCaret,
    splitAtCaret,
    reRecognizeSelection,
    runHistory,
  };
}
