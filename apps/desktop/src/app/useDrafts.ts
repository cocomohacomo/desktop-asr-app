import type { Command, CommandResult, SegmentView } from "@desktop-asr/contract";
import { useEffect, useRef, type RefObject } from "react";
import { minimalSegmentOps } from "./textDiff.ts";
import type { DocumentUpdates } from "./useDocumentUpdates.ts";

/** 発話ごとの、未確定の入力を文書に入れる関数の置き場。 */
export type DraftCommits = Map<string, () => Promise<boolean>>;

/** 本文に打った、まだ文書に入れていない文字の管理。 */
export function useDrafts({
  updates: { docRef, waitChanged },
  send,
  onEditingChange,
  onCommitted,
  commitDraftsRef,
}: {
  updates: DocumentUpdates;
  send: (command: Command) => Promise<CommandResult>;
  onEditingChange: ((editing: boolean) => void) | undefined;
  /** 本文の編集が文書に入った。 */
  onCommitted: () => void;
  commitDraftsRef: RefObject<(() => Promise<boolean>) | null> | undefined;
}) {
  const dirtyIds = useRef(new Set<string>());
  const onEditingChangeRef = useRef(onEditingChange);
  onEditingChangeRef.current = onEditingChange;
  const drafts = useRef(new Map() as DraftCommits).current;
  /** 打った文字をすべて文書に入れる。断られたら false。 */
  const flushDrafts = async () => {
    for (const id of [...dirtyIds.current]) {
      const commit = drafts.get(id);
      if (commit && !(await commit())) return false;
    }
    return true;
  };
  useEffect(() => {
    if (!commitDraftsRef) return undefined;
    commitDraftsRef.current = flushDrafts;
    return () => {
      commitDraftsRef.current = null;
    };
  });

  const noteDirty = (segmentId: string, isDirty: boolean) => {
    const ids = dirtyIds.current;
    if (isDirty) ids.add(segmentId);
    else ids.delete(segmentId);
    onEditingChangeRef.current?.(ids.size > 0);
    const el = window.document.getElementById(`segment-${segmentId}`);
    if (el) {
      if (isDirty) el.dataset.dirty = "";
      else delete el.dataset.dirty;
    }
  };

  const commitText = async (shown: SegmentView, text: string) => {
    const doc = docRef.current;
    const segment = doc?.segments.find((s) => s.id === shown.id);
    if (!doc || !segment) return true;
    // 全文置換は文字ごとの時刻・話者を失うので、いまの本文との差分だけを送る。
    const ops = minimalSegmentOps(segment.id, segment.text, text);
    if (ops.length === 0) return true;
    const result = await send({
      type: "CommitSegmentEdit",
      baseDocRevision: doc.docRevision,
      ops,
    });
    if (result.status === "rejected") return false;
    onCommitted();
    await waitChanged(doc, [segment.id]);
    return true;
  };

  /** 発話を離れた: 打った文字があれば文書に入れる。 */
  const commitLeft = (segmentId: string) => {
    if (dirtyIds.current.has(segmentId)) void drafts.get(segmentId)?.();
  };

  return { drafts, flushDrafts, noteDirty, commitText, commitLeft };
}
