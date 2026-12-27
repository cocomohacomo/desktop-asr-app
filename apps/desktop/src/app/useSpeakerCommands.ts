import type { Command, CommandResult, DocumentView } from "@desktop-asr/contract";
import { useState, type RefObject } from "react";
import { halfWidthDigits, planSpeakerRename, type SpeakerChange, type SpeakerRenamePlan } from "./speakerRename.ts";

/** ほかの発話もまとめて変えるかを確かめる、話者名の変更。 */
export interface PendingRename {
  plan: Extract<SpeakerRenamePlan, { kind: "ask" }>;
  segmentIds: string[];
}

/** 発話の話者を変える操作。 */
export function useSpeakerCommands({
  latestDocument,
  locked,
  run,
  runOnText,
}: {
  latestDocument: RefObject<DocumentView | null>;
  /** 読み取り専用・保存中で編集できない。 */
  locked: boolean;
  run: (command: Command) => Promise<CommandResult>;
  runOnText: (command: Extract<Command, { baseDocRevision: number }>) => Promise<CommandResult>;
}) {
  const [pendingRename, setPendingRename] = useState<PendingRename | null>(null);

  const assignSpeaker = (segmentIds: string[], speakerId: string | null) => {
    const doc = latestDocument.current;
    if (!doc || locked || segmentIds.length === 0) return;
    void runOnText({
      type: "AssignSpeaker",
      baseDocRevision: doc.docRevision,
      target: { kind: "segments", segmentIds },
      speakerId,
    });
  };

  const createAndAssign = async (segmentIds: string[], typed: string) => {
    // コアが付ける名前（全角の数字は半角）で、作った話者を探す。
    const name = halfWidthDigits(typed.trim());
    const created = await run({ type: "CreateSpeaker", name });
    if (created.status === "rejected") return;
    // 作った話者の id は文書の更新で届く。
    for (let i = 0; i < 20; i += 1) {
      const found = latestDocument.current?.speakers.findLast(
        (s) => s.name === name,
      );
      if (found) {
        assignSpeaker(segmentIds, found.id);
        return;
      }
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
  };

  /** 名前欄での話者変更を送る（v3.0 §3.2）。 */
  const applySpeakerChange = (segmentIds: string[], change: SpeakerChange) => {
    const doc = latestDocument.current;
    if (!doc || locked) return;
    if (change.type === "assign") assignSpeaker(segmentIds, change.speakerId);
    else if (change.type === "createAssign") void createAndAssign(segmentIds, change.name);
    else if (change.type === "rename") {
      void run({ type: "RenameSpeaker", speakerId: change.speakerId, name: change.name });
    } else {
      void runOnText({
        type: "MergeSpeakers",
        baseDocRevision: doc.docRevision,
        sourceId: change.sourceId,
        targetId: change.targetId,
      });
    }
  };

  const renameParagraph = (
    segmentIds: string[],
    original: string | null | "mixed",
    name: string,
  ) => {
    const doc = latestDocument.current;
    if (!doc) return;
    const plan = planSpeakerRename({
      speakers: doc.speakers,
      segments: doc.segments,
      paragraphIds: segmentIds,
      original,
      name,
    });
    if (plan.kind === "apply") applySpeakerChange(segmentIds, plan.change);
    else if (plan.kind === "ask") setPendingRename({ plan, segmentIds });
  };

  return {
    assignSpeaker,
    createAndAssign,
    applySpeakerChange,
    renameParagraph,
    pendingRename,
    closeRename: () => setPendingRename(null),
  };
}
