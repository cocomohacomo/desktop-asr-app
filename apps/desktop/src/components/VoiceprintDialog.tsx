import type { SegmentView } from "@desktop-asr/contract";
import { useState } from "react";
import { formatClock } from "../app/format.ts";
import { VOICEPRINT_CONDITIONS } from "../app/voiceprintEligibility.ts";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import styles from "./ConfirmDialog.module.css";
import { tr } from "../i18n.ts";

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
      title={tr("voiceprintDialog.title")}
      body={tr("voiceprintDialog.body")}
      details={[
        {
          label: tr("voiceprintDialog.label"),
          text: formatClock(segment.start, sampleRate) + " – " + formatClock(segment.end, sampleRate),
        },
        {
          label: tr("voiceprintDialog.label2"),
          text: ((segment.end - segment.start) / sampleRate).toFixed(2) + tr("voiceprintDialog.text"),
        },
        {
          label: tr("voiceprintDialog.label3"),
          text: tr("voiceprintDialog.text2", { voiceprintConditions: VOICEPRINT_CONDITIONS }),
        },
        { label: tr("common.destination"), text: tr("voiceprintDialog.text3") },
      ]}
      cancelLabel={tr("voiceprintDialog.cancelLabel")}
      confirmLabel={tr("voiceprintDialog.confirmLabel")}
      confirmDisabled={!trimmed}
      onCancel={onCancel}
      onConfirm={confirm}
    >
      <label className={styles.field}>
        {tr("voiceprintDialog.text4")}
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
