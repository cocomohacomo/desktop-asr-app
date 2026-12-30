import { t } from "../locales/index.ts";
import type { Command, CommandResult, DocumentView, SegmentView } from "@desktop-asr/contract";
import { useMemo, type RefObject } from "react";
import { nextInOrder, reviewQueues } from "./editAssist.ts";

/** 要確認の発話・未校正の発話への移動と、校正済みの印。 */
export function useProofreading({
  segments,
  activeSegmentId,
  latestDocument,
  locked,
  goTo,
  runOnText,
  notify,
}: {
  segments: readonly SegmentView[];
  activeSegmentId: string | null;
  latestDocument: RefObject<DocumentView | null>;
  /** 読み取り専用・保存中で編集できない。 */
  locked: boolean;
  /** 本文のその発話へ移り、操作の対象にする。 */
  goTo: (segmentId: string) => void;
  runOnText: (command: Extract<Command, { baseDocRevision: number }>) => Promise<CommandResult>;
  notify: (message: string) => void;
}) {
  const reviewIds = useMemo(() => {
    const queues = reviewQueues(segments);
    const ids = new Set(Object.values(queues).flat());
    return segments.filter((s) => ids.has(s.id)).map((s) => s.id);
  }, [segments]);
  const goNextReview = () => {
    const next = nextInOrder(
      segments.map((s) => s.id),
      reviewIds,
      activeSegmentId,
    );
    if (next) goTo(next);
  };

  const goPrevReview = () => {
    const order = segments.map((s) => s.id).reverse();
    const prev = nextInOrder(order, [...reviewIds].reverse(), activeSegmentId);
    if (prev) goTo(prev);
  };

  const proofread = useMemo(() => {
    const done = segments.filter((s) => s.reviewed).length;
    return { done, total: segments.length };
  }, [segments]);
  const unproofedIds = useMemo(
    () => segments.filter((s) => !s.reviewed).map((s) => s.id),
    [segments],
  );
  const goUnproofed = (direction: 1 | -1, from: string | null = activeSegmentId) => {
    const order = segments.map((s) => s.id);
    const next =
      direction === 1
        ? nextInOrder(order, unproofedIds, from)
        : nextInOrder([...order].reverse(), [...unproofedIds].reverse(), from);
    if (next) {
      goTo(next);
    } else if (unproofedIds.length === 0 && segments.length > 0) {
      notify(t("useProofreading.goUnproofed"));
    }
  };
  const toggleProofread = (ids: string[]) => {
    const doc = latestDocument.current;
    if (!doc || locked || ids.length === 0) return;
    const targets = doc.segments.filter((s) => ids.includes(s.id));
    const reviewed = !targets.every((s) => s.reviewed);
    void runOnText({ type: "SetSegmentsReviewed", baseDocRevision: doc.docRevision, segmentIds: ids, reviewed })
      .then((result) => {
        // 印をつけたら次の未校正へ進む（範囲選択のときは最後の発話の次）。
        if (result.status !== "rejected" && reviewed && ids.length === 1) {
          goUnproofed(1, ids.at(-1) ?? null);
        }
      });
  };

  return {
    reviewCount: reviewIds.length,
    goNextReview,
    goPrevReview,
    proofread,
    goUnproofed,
    toggleProofread,
  };
}

/** 校正の進み具合（1 件でも済めば 1% 以上、全部済むまで 100% にしない）。 */
export function proofPercent(done: number, total: number): number {
  if (total <= 0 || done <= 0) return 0;
  if (done >= total) return 100;
  return Math.min(99, Math.max(1, Math.floor((done / total) * 100)));
}
