import type {
  BreakSpeakers,
  Command,
  CommandResult,
  DocumentView,
  SegmentView,
  TextPos,
} from "@desktop-asr/contract";
import type { RefObject } from "react";
import { singleLine } from "./bodyText.ts";
import { changedPoint } from "./changedPoint.ts";
import {
  segmentsInSpan,
  selectionPoints,
  selectionSpan,
  spanEditOp,
  type SegmentPoint,
} from "./documentSelection.ts";
import { paragraphOf, segmentSpeakerKey } from "./paragraphs.ts";
import { paragraphTail, planParagraphBreak, planSplitSpeakers } from "./splitSpeakers.ts";
import { graphemeLength, graphemeOffsetFromCodeUnit, graphemeSlice } from "./textOffsets.ts";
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
  onEdit,
}: BodyEditContext) {
  /** 選択を text に置き換える（空なら消す）。span は変換を始めたときの範囲と版。 */
  const editSelection = (
    text: string,
    started?: StartedSpan | null,
    then?: () => void,
  ) => {
    if (!document || readOnly) return;
    const points = started ? null : selectionPoints();
    if (!started && !points) return;
    const line = singleLine(text);
    void withCaret(async () => {
      if (!(await flushDrafts())) return null;
      const doc = docRef.current;
      const range =
        started?.span ??
        (doc && points ? selectionSpan(doc.segments, points.anchor, points.focus) : null);
      if (!doc || !range) return null;
      const ids = segmentsInSpan(doc.segments, range);
      const inside = new Set(ids);
      if (doc.segments.some((s) => inside.has(s.id) && s.locked)) return null;
      const first = doc.segments.find((s) => s.id === range.start.segmentId);
      const at = graphemeSlice(first?.text ?? "", 0, range.start.offset).length;
      const start = doc.segments.findIndex((s) => s.id === range.start.segmentId);
      const next = doc.segments[start + ids.length]?.id;
      const previous = doc.segments[start - 1];
      onEdit();
      const result = await send({
        type: "CommitSegmentEdit",
        // 範囲を取った時点の版（IME の変換中に届いた更新の上に、ずれた位置で書かない, S3-002）。
        // コアはこの版に対して編集し、最新の文書へ重ねる（重ならなければ拒否する）。
        baseDocRevision: started?.revision ?? doc.docRevision,
        ops: [spanEditOp(range, line)],
      });
      if (result.status === "rejected") return null;
      const after = await waitChanged(doc, ids);
      const has = (id: string | undefined) =>
        id !== undefined && Boolean(after?.segments.some((s) => s.id === id));
      if (has(range.start.segmentId)) {
        return { segmentId: range.start.segmentId, codeUnit: at + line.length };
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
      if (offset > 0 && offset < length) {
        const result = await send({
          type: "BreakParagraph",
          baseDocRevision: doc.docRevision,
          at: { segmentId: segment.id, offset },
        });
        if (result.status === "rejected") return null;
        const after = await waitChanged(doc, [segment.id]);
        const right = rightOf(doc, after, segment.text.slice(point.codeUnit), at.index);
        return right ? { segmentId: right.id, codeUnit: 0 } : null;
      }
      // 発話の境目なら、後ろの発話から新しい段落。段落の終わりなら次の段落へ移るだけ。
      const next = offset === 0 ? segment : paragraph?.segments[place + 1];
      if (!next) {
        const following = all[index + 1]?.segments[0];
        return following ? { segmentId: following.id, codeUnit: 0 } : stay;
      }
      if (next === paragraph?.segments[0] || next.locked) return stay;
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
        const right = rightOf(doc, after, segment.text.slice(point.codeUnit), index);
        return done(right, Boolean(plan?.guessed), after?.docRevision ?? 0);
      }
      // 先頭・末尾では発話は分けず、その境目で段落を区切る（末尾なら次の発話から新しい段落）。
      const target = doc.segments[offset === 0 ? index : index + 1];
      const before = doc.segments[offset === 0 ? index - 1 : index];
      if (!target || !before || segmentSpeakerKey(before) !== segmentSpeakerKey(target)) return null;
      const plan = planParagraphBreak(doc.segments, doc.segments.indexOf(target), speakerIds);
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
      const point = after && changedPoint(before.segments, after.segments);
      // 話者や印だけが変わったときは、その発話の中のキャレットを動かさない。
      if (!point || (!point.textChanged && point.segmentId === caret?.segmentId)) return null;
      return { ...point, center: true };
    });
  };

  return { editSelection, breakAtCaret, splitAtCaret, runHistory };
}
