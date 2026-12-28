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
      title="切り取った音声を廃棄して保存しますか？"
      body={
        (purpose === "continue" ? "続けるには、切り取りを保存する必要があります。\n" : "") +
        "保存すると、切り取った所は元に戻せません。"
      }
      details={[
        { label: "音声", text: `${trimSummary(document) ?? ""}を廃棄` },
        { label: "本文", text: cuts > 0 ? `発話 ${cuts} 件の全部か一部が消える` : "変わらない" },
        {
          label: "以前の版",
          text:
            purpose === "saveAs"
              ? "元の文書のファイルは切り取る前のまま残る"
              : "この文書の保存履歴とバックアップも消える",
        },
        { label: "元の音声", text: "取り込んだ元の音声ファイルは残る" },
      ]}
      confirmLabel={purpose === "saveAs" ? "保存先を選ぶ" : "廃棄して保存"}
      onCancel={() => onClose(false)}
      onConfirm={() => onClose(true)}
    />
  );
}
