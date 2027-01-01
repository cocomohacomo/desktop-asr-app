import type {
  Command,
  CommandResult,
  DocumentView,
  VoiceprintLibraryView,
  VoiceprintProfileView,
} from "@desktop-asr/contract";
import { AudioLines, Trash2 } from "lucide-react";
import { useState } from "react";
import { ENROLL_MIN_SECONDS } from "../app/limits.ts";
import { nameKey } from "../app/speakerRename.ts";
import { voiceprintEnrollBlocker } from "../app/voiceprintEligibility.ts";
import { voiceprintSegment, type VoiceprintRequest } from "../app/voiceprintSource.ts";
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import { PersonRow } from "./PersonRow.tsx";
import styles from "./PersonRow.module.css";
import { tr } from "../i18n.ts";

/** 声紋ストアを使えないときの説明（使えるなら null）。 */
function storeProblem(voiceprints: VoiceprintLibraryView | null): string | null {
  const state = voiceprints?.state;
  if (!state || state.kind === "loading") return tr("common.loading");
  return state.kind === "ready" ? null : tr("voiceprintList.unavailable", { reason: state.reason });
}

/** この PC の声紋の一覧（すべての文書で共通）。話者の一覧と同じ 1 人 1 行で、その場で直す。 */
export function VoiceprintList({
  voiceprints,
  document,
  activeSegmentId,
  readOnly,
  opened,
  onOpen,
  onCommand,
  onEnroll,
}: {
  voiceprints: VoiceprintLibraryView | null;
  document: DocumentView;
  activeSegmentId: string | null;
  /** 文書を編集できない（声紋の改名などはできる）。 */
  readOnly: boolean;
  /** 詳しい操作を開いている声紋。 */
  opened: string | null;
  onOpen: (id: string | null) => void;
  onCommand: (command: Command) => Promise<CommandResult>;
  onEnroll: (request: VoiceprintRequest) => void;
}) {
  const [error, setError] = useState<string | null>(null);
  const [removing, setRemoving] = useState<VoiceprintProfileView | null>(null);
  const problem = storeProblem(voiceprints);
  const profiles = problem === null ? (voiceprints?.profiles ?? []) : [];
  const busy = problem !== null || Boolean(voiceprints?.working);

  const run = async (command: Command) => {
    const result = await onCommand(command);
    setError(result.status === "rejected" ? result.message : null);
    return result.status === "accepted";
  };

  /** 声を足す。この文書に同じ名前の話者がいればその人の発話、いなければカーソルのある発話を使う。 */
  const addVoice = (profile: VoiceprintProfileView) => {
    const key = nameKey(profile.displayName);
    const speaker = document.speakers.find((s) => nameKey(s.name) === key);
    const active = document.segments.find((s) => s.id === activeSegmentId);
    const rate = document.audio?.sampleRate ?? 0;
    const segment = speaker ? voiceprintSegment(document, speaker.id, activeSegmentId) : active;
    const reason = !segment
      ? speaker
        ? tr("speakerManager.noVoice", { name: profile.displayName, min: ENROLL_MIN_SECONDS })
        : tr("voiceprintList.noCaret")
      : voiceprintEnrollBlocker(segment, rate, Boolean(document.audio), readOnly);
    setError(reason);
    if (segment && reason === null) {
      onEnroll({ segmentId: segment.id, displayName: profile.displayName, profileId: profile.id });
    }
  };

  return (
    <section className={styles.section} aria-labelledby="voiceprints-head">
      <h3 className={styles.head} id="voiceprints-head">
        {tr("voiceprintList.label")}
        <span className={styles.scope}>{tr("voiceprintList.scope", { count: profiles.length })}</span>
      </h3>
      <p className={styles.note}>{tr("voiceprintList.note")}</p>
      {error && (
        <p className={styles.error} role="alert">
          {error}
        </p>
      )}
      <ul className={styles.list} aria-labelledby="voiceprints-head">
        {profiles.map((profile) => {
          const name = profile.displayName;
          return (
            <PersonRow
              key={profile.id}
              rowId={`voiceprint-${profile.id}`}
              name={name}
              nameLabel={tr("voiceprintList.nameLabel", { name })}
              mark={<AudioLines className={styles.glyph} size={14} aria-hidden="true" />}
              figure={tr("voiceprintList.seconds", { seconds: Math.round(profile.seconds) })}
              figureTitle={tr("voiceprintList.secondsTitle", { samples: profile.samples })}
              disabled={false}
              onRename={(next) =>
                run({ type: "RenameVoiceprint", profileId: profile.id, displayName: next })
              }
              remove={{
                icon: Trash2,
                label: tr("voiceprintList.remove", { name }),
                tip: tr("voiceprintList.removeTip"),
                disabled: busy,
                onClick: () => setRemoving(profile),
              }}
              open={opened === profile.id}
              onToggle={() => onOpen(opened === profile.id ? null : profile.id)}
              details={
                <div className={styles.line}>
                  <span>{tr("voiceprintList.voice")}</span>
                  <Button disabled={busy || readOnly} onClick={() => addVoice(profile)}>
                    {tr("speakerManager.addVoice")}
                  </Button>
                </div>
              }
            >
              <button
                type="button"
                className={`${styles.state} ${profile.active ? styles.on : ""}`}
                aria-pressed={profile.active}
                title={tr("voiceprintList.activeTip")}
                disabled={busy}
                onClick={() =>
                  void run({
                    type: "SetVoiceprintActive",
                    profileId: profile.id,
                    active: !profile.active,
                  })
                }
              >
                {profile.active ? tr("librariesScreen.text9") : tr("librariesScreen.text10")}
              </button>
            </PersonRow>
          );
        })}
        {profiles.length === 0 && (
          <li className={styles.empty}>{problem ?? tr("voiceprintList.empty")}</li>
        )}
      </ul>
      {removing && (
        <VoiceprintDeleteDialog
          name={removing.displayName}
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            setRemoving(null);
            void run({ type: "DeleteVoiceprint", profileId: removing.id });
          }}
        />
      )}
    </section>
  );
}

/** 声紋を消す前の確認。文書の話者を外すのと違い、元に戻せず、ほかの文書にも効く。 */
export function VoiceprintDeleteDialog({
  name,
  onCancel,
  onConfirm,
}: {
  name: string;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  return (
    <ConfirmDialog
      title={tr("voiceprintList.title")}
      body={tr("voiceprintList.body")}
      details={[
        { label: tr("speakerManager.target"), text: tr("common.quoted", { text: name }) },
        { label: tr("common.change"), text: tr("voiceprintList.removeChange") },
        { label: tr("speakerManager.undo"), text: tr("voiceprintList.removeUndo") },
      ]}
      confirmLabel={tr("voiceprintList.removeConfirm")}
      onCancel={onCancel}
      onConfirm={onConfirm}
    />
  );
}
