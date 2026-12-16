import type { SegmentView } from "@desktop-asr/contract";
import { formatClock } from "../app/format.ts";
import { VOICEPRINT_CONDITIONS } from "../app/voiceprintEligibility.ts";
import { ConfirmDialog } from "./ConfirmDialog.tsx";

export interface VoiceprintDialogProps {
  segment: SegmentView;
  displayName: string;
  sampleRate: number;
  onCancel: () => void;
  onConfirm: () => void;
}

/** 発話の音声から声紋を登録する前の確認（コマンドメニューの「声紋を登録」）。 */
export function VoiceprintDialog({
  segment,
  displayName,
  sampleRate,
  onCancel,
  onConfirm,
}: VoiceprintDialogProps) {
  return (
    <ConfirmDialog
      title="声紋を登録します"
      body="この発話の音声から声紋を作成し、このPCの暗号化声紋ストアへ保存します。声紋は他のプロジェクトでも識別に利用できます。"
      details={[
        { label: "登録名", text: displayName },
        {
          label: "音声範囲",
          text: formatClock(segment.start, sampleRate) + " – " + formatClock(segment.end, sampleRate),
        },
        {
          label: "長さ",
          text: ((segment.end - segment.start) / sampleRate).toFixed(2) + " 秒",
        },
        {
          label: "条件",
          text: VOICEPRINT_CONDITIONS + "。満たさないときは登録せず、理由をお知らせします。",
        },
        { label: "保存先", text: "このPCのASRライブラリ暗号化声紋ストア" },
      ]}
      cancelLabel="登録しない"
      confirmLabel="この音声で登録"
      onCancel={onCancel}
      onConfirm={onConfirm}
    />
  );
}
