import type {
  Command,
  CommandResult,
  DocumentView,
} from "@desktop-asr/contract";
import { X } from "lucide-react";
import { useState } from "react";
import { formatClock, formatShort } from "../app/format.ts";
import { primarySpeakerLabel } from "../app/speakerText.ts";
import {
  VOICEPRINT_CONDITIONS,
  voiceprintEnrollBlocker,
} from "../app/voiceprintEligibility.ts";
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import { IconButton } from "./IconButton.tsx";
import styles from "./SegmentActions.module.css";

export interface SegmentActionsProps {
  document: DocumentView;
  selected: ReadonlySet<string>;
  readOnly: boolean;
  onCommand: (command: Command) => Promise<CommandResult>;
  onClear: () => void;
}

/**
 * 本文で選んだ発話の操作（結合・試聴・声紋登録・話者の変更）。
 * v3.0 では Alt+Enter（その場の操作）のメニューの中に出す。
 */
export function SegmentActions({
  document,
  selected,
  readOnly,
  onCommand,
  onClear,
}: SegmentActionsProps) {
  const [confirmMerge, setConfirmMerge] = useState(false);
  const [pendingVoiceprint, setPendingVoiceprint] = useState<{
    segmentId: string;
    displayName: string;
  } | null>(null);
  const rate = document.audio?.sampleRate ?? 16_000;
  const names = new Map(document.speakers.map((s) => [s.id, s.name] as const));
  const count = selected.size;
  const single =
    count === 1
      ? (document.segments.find((s) => selected.has(s.id)) ?? null)
      : null;
  const canAudition = Boolean(single && document.audio && !single.locked);
  const voiceprintBlocker = single
    ? voiceprintEnrollBlocker(single, rate, Boolean(document.audio), readOnly)
    : "発話を 1 件だけ選んでください";

  const audition = async () => {
    if (!single || !canAudition) return;
    const result = await onCommand({
      type: "SetLoopSegment",
      segmentId: single.id,
    });
    if (result.status === "rejected") return;
    await onCommand({ type: "SetPlaybackMode", mode: "segmentLoop" });
  };
  const requestVoiceprint = () => {
    if (!single || voiceprintBlocker !== null) return;
    const currentName = primarySpeakerLabel(single, names);
    const suggestedName = currentName === "未割当" ? "新規話者" : currentName;
    const displayName = window.prompt("声紋の表示名", suggestedName);
    if (!displayName?.trim()) return;
    setPendingVoiceprint({
      segmentId: single.id,
      displayName: displayName.trim(),
    });
  };
  const assign = (speakerId: string | null) =>
    void onCommand({
      type: "AssignSpeaker",
      baseDocRevision: document.docRevision,
      target: { kind: "segments", segmentIds: [...selected] },
      speakerId,
    });

  return (
    <section className={styles.block} aria-label="選択した発話の操作">
      <div className={styles.blockHead}>
        <span className={styles.blockTitle}>
          {count} 件の発話を選択
          {single && (
            <span className={styles.blockMeta}>
              {formatShort(single.start, rate)} ·{" "}
              {primarySpeakerLabel(single, names)}
            </span>
          )}
        </span>
        <IconButton icon={X} label="選択を解除" onClick={onClear} />
      </div>
      <div className={styles.actionGrid}>
        <Button
          disabled={readOnly || count < 2}
          title={
            count < 2
              ? "Ctrl・Shift を押しながら本文の左の欄を押すと複数選べます"
              : "選んだ発話を 1 つに結合"
          }
          onClick={() => setConfirmMerge(true)}
        >
          結合
        </Button>
        <Button
          disabled={!canAudition}
          title={
            canAudition
              ? "選んだ発話をループ再生して試聴"
              : "音声があり、再認識でロックしていない発話を 1 件選んでください"
          }
          onClick={() => void audition()}
        >
          試聴
        </Button>
        <Button
          disabled={voiceprintBlocker !== null}
          title={
            voiceprintBlocker === null
              ? "選んだ発話を暗号化声紋ストアへ登録"
              : `声紋登録できません: ${voiceprintBlocker}`
          }
          onClick={requestVoiceprint}
        >
          声紋登録
        </Button>
      </div>
      <label className={styles.inlineField}>
        話者を変更
        <select
          value=""
          disabled={readOnly}
          onChange={(e) => {
            const value = e.target.value;
            if (value === "") return;
            assign(value === "__none" ? null : value);
          }}
        >
          <option value="">選ぶ…</option>
          {document.speakers.map((speaker) => (
            <option key={speaker.id} value={speaker.id}>
              {speaker.name}
            </option>
          ))}
          <option value="__none">未割当</option>
        </select>
      </label>

      {confirmMerge && (
        <ConfirmDialog
          title="選択した発話を結合します"
          body={
            `${count} 件を 1 つの発話に結合します。\n` +
            "元に戻すで戻せます。再認識中の発話は結合できません。"
          }
          confirmLabel="結合する"
          onCancel={() => setConfirmMerge(false)}
          onConfirm={() => {
            setConfirmMerge(false);
            void onCommand({
              type: "MergeSegments",
              baseDocRevision: document.docRevision,
              segmentIds: [...selected],
            }).then(onClear);
          }}
        />
      )}
      {pendingVoiceprint && single?.id === pendingVoiceprint.segmentId && (
        <ConfirmDialog
          title="声紋を登録します"
          body="この発話の音声から声紋を作成し、このPCの暗号化声紋ストアへ保存します。声紋は他のプロジェクトでも識別に利用できます。"
          details={[
            { label: "登録名", text: pendingVoiceprint.displayName },
            {
              label: "音声範囲",
              text:
                formatClock(single.start, rate) +
                " – " +
                formatClock(single.end, rate),
            },
            {
              label: "長さ",
              text: ((single.end - single.start) / rate).toFixed(2) + " 秒",
            },
            {
              label: "条件",
              text:
                VOICEPRINT_CONDITIONS +
                "。満たさないときは登録せず、理由をお知らせします。",
            },
            { label: "保存先", text: "このPCのASRライブラリ暗号化声紋ストア" },
          ]}
          cancelLabel="登録しない"
          confirmLabel="この音声で登録"
          onCancel={() => setPendingVoiceprint(null)}
          onConfirm={() => {
            void onCommand({
              type: "EnrollVoiceprint",
              profileId: null,
              displayName: pendingVoiceprint.displayName,
              from: single.start,
              to: single.end,
            }).then((result) => {
              if (result.status !== "rejected") setPendingVoiceprint(null);
            });
          }}
        />
      )}
    </section>
  );
}
