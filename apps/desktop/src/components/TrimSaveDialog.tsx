import { t } from "../locales/index.ts";
import type { DocumentView } from "@desktop-asr/contract";
import { trimSummary } from "../app/trim.ts";
import { ConfirmDialog } from "./ConfirmDialog.tsx";

/** 保存する理由。`continue` は、文字起こし・書き出しの前に保存する。 */
export type TrimSavePurpose = "save" | "saveAs" | "continue";

/** 切り取った音声のある文書を保存する前の確認（保存すると戻せない）。 */
export function TrimSaveDialog({
  document,
  purpose,
  onClose,
}: {
  document: DocumentView;
  purpose: TrimSavePurpose;
  onClose: (ok: boolean) => void;
}) {
  const cuts = new Set(document.trim?.discarded.map((part) => part.segmentId)).size;
  return (
    <ConfirmDialog
      title={t("trimSaveDialog.title")}
      body={
        purpose === "continue"
          ? t("trimSaveDialog.bodyContinue")
          : t("trimSaveDialog.body")
      }
      details={[
        { label: t("trimSaveDialog.audio"), text: t("trimSaveDialog.audioText", { document: trimSummary(document) ?? "" }) },
        { label: t("common.body"), text: cuts > 0 ? t("trimSaveDialog.segmentsText", { cuts }) : t("trimSaveDialog.unchanged") },
        {
          label: t("trimSaveDialog.previous"),
          text:
            purpose === "saveAs"
              ? t("trimSaveDialog.previousFile")
              : t("trimSaveDialog.previousHistory"),
        },
        { label: t("trimSaveDialog.source"), text: t("trimSaveDialog.sourceText") },
      ]}
      confirmLabel={purpose === "saveAs" ? t("trimSaveDialog.chooseDestination") : t("trimSaveDialog.confirm")}
      onCancel={() => onClose(false)}
      onConfirm={() => onClose(true)}
    />
  );
}
