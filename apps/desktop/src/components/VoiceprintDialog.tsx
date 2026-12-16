import type { SegmentView } from "@desktop-asr/contract";
import { useState } from "react";
import { formatClock } from "../app/format.ts";
import { VOICEPRINT_CONDITIONS } from "../app/voiceprintEligibility.ts";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import styles from "./ConfirmDialog.module.css";

export interface VoiceprintDialogProps {
  segment: SegmentView;
  /** 登録名の初期値（いまの話者名）。 */
  initialName: string;
  sampleRate: number;
  onCancel: () => void;
  onConfirm: (displayName: string) => void;
}

/** 発話の音声から声紋を登録する前の確認（コマンドメニューの「声紋を登録」）。登録名はここで決める。 */
export function VoiceprintDialog({
  segment,
  initialName,
  sampleRate,
  onCancel,
  onConfirm,
}: VoiceprintDialogProps) {
  const [name, setName] = useState(initialName);
  const trimmed = name.trim();
  const confirm = () => {
    if (trimmed) onConfirm(trimmed);
  };
  return (
    <ConfirmDialog
      title="声紋を登録します"
      body="この発話の音声から声紋を作成し、このPCの暗号化声紋ストアへ保存します。声紋は他のプロジェクトでも識別に利用できます。"
      details={[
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
      confirmDisabled={!trimmed}
      onCancel={onCancel}
      onConfirm={confirm}
    >
      <label className={styles.field}>
        登録名
        <input
          data-autofocus
          value={name}
          onChange={(event) => setName(event.target.value)}
          onFocus={(event) => event.currentTarget.select()}
          onKeyDown={(event) => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
            event.preventDefault();
            confirm();
          }}
        />
      </label>
    </ConfirmDialog>
  );
}
