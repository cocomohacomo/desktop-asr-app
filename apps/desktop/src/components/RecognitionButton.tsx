import type { AsrStatus, Command } from "@desktop-asr/contract";
import { Captions, CircleStop } from "lucide-react";

import { IconButton } from "./IconButton.tsx";

export interface RecognitionButtonProps {
  asr?: AsrStatus;
  /** 始められない理由。無ければ始められる。 */
  disabledReason?: string;
  /** 文字起こしを始めるキーの表記。 */
  startKeys: string;
  /** 止めるキーの表記。 */
  stopKey?: string;
  onCommand: (command: Command) => unknown;
}

/**
 * 音声ファイル全体の文字起こしの開始と停止。
 * 実行中（`asr.jobId` がある間）は停止ボタンになる。録音中の認識・再認識は対象外。
 */
export function RecognitionButton({
  asr,
  disabledReason,
  startKeys,
  stopKey,
  onCommand,
}: RecognitionButtonProps) {
  const jobId = asr?.jobId;
  if (jobId) {
    const stopping = asr.state === "cancelling";
    return (
      <IconButton
        icon={CircleStop}
        text="認識停止"
        label={stopping ? "文字起こしを停止しています" : `文字起こしを停止する${stopKey ? `（${stopKey}）` : ""}`}
        tip="ここまでの文字は残ります。後で続きから始められます。"
        disabled={stopping}
        onClick={() => void onCommand({ type: "CancelJob", jobId })}
      />
    );
  }
  return (
    <IconButton
      icon={Captions}
      text="文字起こし"
      label={
        disabledReason ??
        `${asr?.resumable ? "続きから文字起こし" : "文字起こし"}（${startKeys}）`
      }
      tip={
        disabledReason === undefined
          ? "開いている音声を最初から最後まで聞き取り、話した内容を文字にします。"
          : undefined
      }
      disabled={disabledReason !== undefined}
      onClick={() => void onCommand({ type: "StartRecognition" })}
    />
  );
}
