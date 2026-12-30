import { t } from "../locales/index.ts";
import type { DocumentView, SegmentView } from "@desktop-asr/contract";
import type { exportCommands } from "./exportCommands.ts";
import { areAdjacent } from "./paragraphJoin.ts";
import type { Paragraph } from "./paragraphs.ts";
import { graphemes } from "./textOffsets.ts";
import type { DocumentSession } from "./useDocumentSession.ts";

/** 対象の発話への操作（コマンドメニューとショートカットの両方から呼ぶ）。 */
export function segmentCommands({
  document,
  segmentIds,
  readOnly,
  session,
  paragraphs,
  exporting,
}: {
  document: DocumentView;
  segmentIds: readonly string[];
  /** 読み取り専用・保存中で編集できない。 */
  readOnly: boolean;
  session: Pick<DocumentSession, "run" | "recognitionLocks">;
  paragraphs: readonly Paragraph[];
  exporting: Pick<ReturnType<typeof exportCommands>, "copyWithSpeakers">;
}) {
  const ids = new Set(segmentIds);
  const targets = document.segments.filter((s) => ids.has(s.id));
  const noTarget = targets.length === 0 ? t("segmentCommands.noTarget") : null;
  const editBlock = readOnly ? t("common.notEditableNow") : noTarget;
  /** 再認識できない理由。 */
  const recognizeBlock =
    editBlock ??
    (!document.audio
      ? t("common.noAudio")
      : targets.some((s) => s.locked)
        ? t("segmentCommands.recognizeBlock")
        : null);
  /** 結合できない理由。 */
  const mergeBlock =
    editBlock ??
    (targets.length < 2
      ? t("segmentCommands.mergeNeedTwo")
      : areAdjacent(document.segments, ids)
        ? null
        : t("segmentCommands.mergeNeedAdjacent"));
  const lock = session.recognitionLocks.find((l) =>
    targets.some((t) => l.lockedSegmentIds.includes(t.id)),
  );
  return {
    targets,
    noTarget,
    recognizeBlock,
    mergeBlock,
    reRecognize: () => {
      const first = targets[0];
      const last = targets.at(-1);
      if (first && last) {
        void session.run({ type: "ReRecognizeRange", from: first.start, to: last.end });
      }
    },
    reRecognizeChunks: () => {
      const chunkIds = [...new Set(targets.flatMap((t) => t.chunkIds))];
      if (chunkIds.length > 0) void session.run({ type: "RequestReRecognition", chunkIds });
    },
    /** 再認識中の発話なら、その再認識を取り消す。 */
    cancelReRecognition:
      lock && lock.state !== "cancelling"
        ? () => void session.run({ type: "CancelJob", jobId: lock.jobId })
        : undefined,
    /** キャレットだけなら、その段落。 */
    copyWithSpeakers: () => {
      const only = targets.length === 1 ? targets[0]! : null;
      const paragraph =
        only && paragraphs.find((p) => p.segments.some((s) => s.id === only.id));
      void exporting.copyWithSpeakers((paragraph ? paragraph.segments : targets).map((s) => s.id));
    },
  };
}

/** 発話の中で、キャレット（UTF-16 の位置）にいちばん近い提案。 */
export function nearestSuggestion(segment: Pick<SegmentView, "text" | "suggestions">, codeUnit: number) {
  const at = graphemes(segment.text.slice(0, codeUnit)).length;
  const distance = (s: { from: number; to: number }) => Math.max(0, s.from - at, at - s.to);
  return [...segment.suggestions].sort((a, b) => distance(a) - distance(b))[0];
}
