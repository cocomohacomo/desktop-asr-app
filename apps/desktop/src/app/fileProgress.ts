import { t } from "../locales/index.ts";
import { useEffect, useState } from "react";
import type { FileOperation, FileProgressView } from "@desktop-asr/contract";

/** 開く・保存の途中の進み具合。 */
export interface FileProgress extends FileProgressView {
  operation: FileOperation;
}

/** これより早く終わる開く・保存では、進み具合を出さない（自動の保存などでちらつかせない）。 */
export const PROGRESS_DELAY_MS = 400;

const VERB: Record<FileOperation, string> = {
  open: t("fileProgress.verbOpen"),
  save: t("fileProgress.verbSave"),
};

const STAGE: Record<FileProgressView["stage"], string> = {
  waiting: t("fileProgress.stageWaiting"),
  reading: t("fileProgress.stageReading"),
  writing: t("fileProgress.stageWriting"),
  syncing: t("fileProgress.stageSyncing"),
  verifying: t("fileProgress.stageVerifying"),
  caching: t("fileProgress.stageCaching"),
  preparing: t("fileProgress.stagePreparing"),
};

/** 測れた割合（0〜99）。測れない段階は null。 */
export function progressPercent({ progress }: FileProgressView): number | null {
  if (progress.kind !== "determinate" || progress.total <= 0) return null;
  return Math.floor((progress.done / progress.total) * 100);
}

export function progressVerb(progress: FileProgress): string {
  return VERB[progress.operation];
}

export function progressDetail(progress: FileProgress): string {
  return `${progress.name}: ${STAGE[progress.stage]}`;
}

/** 始まってから少したっても終わらないときだけ、進み具合を返す。 */
export function useShownProgress(progress: FileProgress | null): FileProgress | null {
  const operation = progress?.operation ?? null;
  const [shown, setShown] = useState<FileOperation | null>(null);
  useEffect(() => {
    if (!operation) return;
    const timer = setTimeout(() => setShown(operation), PROGRESS_DELAY_MS);
    return () => {
      clearTimeout(timer);
      setShown(null);
    };
  }, [operation]);
  return progress && shown === operation ? progress : null;
}
