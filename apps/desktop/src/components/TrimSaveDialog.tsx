import type { DocumentView } from "@desktop-asr/contract";
import { trimSummary } from "../app/trim.ts";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import { tr } from "../i18n.ts";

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
      title={tr("trimSaveDialog.title")}
      body={
        (purpose === "continue" ? tr("trimSaveDialog.body") : "") +
        tr("trimSaveDialog.body2")
      }
      details={[
        { label: tr("common.audio"), text: tr("trimSaveDialog.text", { trimSummary: trimSummary(document) ?? "" }) },
        { label: tr("common.body"), text: cuts > 0 ? tr("trimSaveDialog.text2", { cuts }) : tr("trimSaveDialog.text3") },
        {
          label: tr("trimSaveDialog.label"),
          text:
            purpose === "saveAs"
              ? tr("trimSaveDialog.text4")
              : tr("trimSaveDialog.text5"),
        },
        { label: tr("trimSaveDialog.label2"), text: tr("trimSaveDialog.text6") },
      ]}
      confirmLabel={purpose === "saveAs" ? tr("trimSaveDialog.confirmLabel") : tr("trimSaveDialog.confirmLabel2")}
      onCancel={() => onClose(false)}
      onConfirm={() => onClose(true)}
    />
  );
}
