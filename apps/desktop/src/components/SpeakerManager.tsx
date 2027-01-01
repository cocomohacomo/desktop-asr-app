import type {
  Command,
  CommandResult,
  DocumentView,
  SpeakerView,
  VoiceprintLibraryView,
} from "@desktop-asr/contract";
import { UserCheck, UserMinus } from "lucide-react";
import { useMemo, useRef, useState, type FormEvent } from "react";
import { ENROLL_MIN_SECONDS } from "../app/limits.ts";
import { formatTalkTime, speakerTalkTime, speakerUsage } from "../app/speakerUsage.ts";
import { speakerColorIndex } from "../app/timelineView.ts";
import { voiceprintOf, voiceprintSegment, type VoiceprintRequest } from "../app/voiceprintSource.ts";
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import { IconButton } from "./IconButton.tsx";
import { InlineField } from "./InlineField.tsx";
import { PersonRow } from "./PersonRow.tsx";
import styles from "./PersonRow.module.css";
import { VoiceprintList } from "./VoiceprintList.tsx";
import { tr } from "../i18n.ts";

export interface SpeakerManagerProps {
  document: DocumentView;
  voiceprints: VoiceprintLibraryView | null;
  readOnly: boolean;
  onCommand: (command: Command) => Promise<CommandResult>;
  activeSegmentId: string | null;
  /** 本文で選んでいる発話（一覧から一括で割り当てる, UX-05）。 */
  selectedSegmentIds?: string[];
  /** 声紋を登録する前の確認を開く。 */
  onEnroll: (request: VoiceprintRequest) => void;
}

/**
 * UX-05: 話者の管理。上にこの文書の話者、下にこの PC の声紋を、同じ形の 1 人 1 行で並べる。
 * 話者の操作は 1 操作として元に戻せる。声紋は文書の外にあり、消すと元に戻せない。
 */
export function SpeakerManager({
  document,
  voiceprints,
  readOnly,
  onCommand,
  activeSegmentId,
  selectedSegmentIds = [],
  onEnroll,
}: SpeakerManagerProps) {
  const [newName, setNewName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [merge, setMerge] = useState<{ source: SpeakerView; target: SpeakerView } | null>(null);
  const [removing, setRemoving] = useState<SpeakerView | null>(null);
  const [opened, setOpened] = useState<string | null>(null);
  const [openedVoiceprint, setOpenedVoiceprint] = useState<string | null>(null);
  const firstField = useRef<HTMLInputElement | null>(null);
  const usage = useMemo(() => speakerUsage(document.segments), [document.segments]);
  const talkTime = useMemo(() => speakerTalkTime(document.segments), [document.segments]);
  const colors = useMemo(() => speakerColorIndex(document.speakers), [document.speakers]);
  const talkTotal = [...talkTime.values()].reduce((a, b) => a + b, 0);
  const rate = document.audio?.sampleRate ?? 16_000;
  const profiles = voiceprints?.profiles ?? [];
  const storeReady = voiceprints?.state.kind === "ready";
  const unassigned = usage.get("") ?? 0;

  const run = async (command: Command) => {
    const result = await onCommand(command);
    setError(result.status === "rejected" ? result.message : null);
    return result.status === "accepted";
  };

  const create = (event: FormEvent) => {
    event.preventDefault();
    void run({ type: "CreateSpeaker", name: newName }).then((ok) => {
      if (ok) setNewName("");
    });
  };

  const enroll = (speaker: SpeakerView, profileId?: string) => {
    const segment = voiceprintSegment(document, speaker.id, activeSegmentId);
    if (!segment) {
      setError(tr("speakerManager.noVoice", { name: speaker.name, min: ENROLL_MIN_SECONDS }));
      return;
    }
    setError(null);
    onEnroll({ segmentId: segment.id, displayName: speaker.name, profileId });
  };

  const showVoiceprint = (id: string) => {
    setOpenedVoiceprint(id);
    window.requestAnimationFrame(() =>
      window.document.getElementById(`voiceprint-${id}`)?.scrollIntoView({ block: "nearest" }),
    );
  };

  return (
    <>
      <section className={styles.section} aria-labelledby="speakers-head">
        <h3 className={styles.head} id="speakers-head">
          {tr("speakerManager.label")}
          <span className={styles.scope}>{tr("speakerManager.scope", { count: document.speakers.length })}</span>
        </h3>
        {error && (
          <p className={styles.error} role="alert">
            {error}
          </p>
        )}
        <ul className={styles.list} aria-labelledby="speakers-head">
          {document.speakers.map((speaker) => {
            const samples = talkTime.get(speaker.id) ?? 0;
            const share = talkTotal > 0 ? Math.round((samples / talkTotal) * 100) : 0;
            const count = usage.get(speaker.id) ?? 0;
            const voiceprint = voiceprintOf(profiles, speaker.name);
            const others = document.speakers.filter((s) => s.id !== speaker.id);
            const { name } = speaker;
            return (
              <PersonRow
                key={speaker.id}
                name={name}
                nameLabel={tr("speakerManager.nameLabel", { name })}
                mark={
                  <span
                    className={styles.dot}
                    style={{ background: `var(--speaker-${colors.get(speaker.id) ?? 1})` }}
                    aria-hidden="true"
                  />
                }
                // 割り当てのボタンが出ている間は、割合の代わりに名前を広く出す。
                figure={selectedSegmentIds.length > 0 ? null : `${share}%`}
                figureTitle={tr("speakerManager.figureTitle", { count, time: formatTalkTime(samples, rate) })}
                disabled={readOnly}
                onRename={(next) => run({ type: "RenameSpeaker", speakerId: speaker.id, name: next })}
                remove={{
                  icon: UserMinus,
                  label: tr("speakerManager.remove", { name }),
                  tip: tr("speakerManager.removeTip"),
                  disabled: readOnly,
                  onClick: () => setRemoving(speaker),
                }}
                open={opened === speaker.id}
                onToggle={() => setOpened(opened === speaker.id ? null : speaker.id)}
                details={
                  <>
                    <label className={styles.line}>
                      <span>{tr("speakerManager.role")}</span>
                      <InlineField
                        framed
                        value={speaker.role ?? ""}
                        label={tr("speakerManager.roleLabel", { name })}
                        placeholder={tr("speakerManager.rolePlaceholder")}
                        disabled={readOnly}
                        onCommit={(role) =>
                          run({ type: "SetSpeakerRole", speakerId: speaker.id, role: role || null })
                        }
                      />
                    </label>
                    <label className={styles.line}>
                      <span>{tr("speakerManager.merge")}</span>
                      <select
                        aria-label={tr("speakerManager.mergeLabel", { name })}
                        value=""
                        disabled={readOnly || others.length === 0}
                        onChange={(event) => {
                          const target = others.find((s) => s.id === event.target.value);
                          if (target) setMerge({ source: speaker, target });
                        }}
                      >
                        <option value="">{tr("speakerManager.mergeChoose")}</option>
                        {others.map((other) => (
                          <option key={other.id} value={other.id}>
                            {other.name}
                          </option>
                        ))}
                      </select>
                    </label>
                    <div className={styles.line}>
                      <span>{tr("speakerManager.voiceprint")}</span>
                      <Button
                        disabled={readOnly || !storeReady || voiceprints?.working}
                        onClick={() => enroll(speaker, voiceprint?.id)}
                      >
                        {voiceprint ? tr("speakerManager.addVoice") : tr("speakerManager.enrollVoice")}
                      </Button>
                    </div>
                  </>
                }
              >
                {selectedSegmentIds.length > 0 && (
                  <IconButton
                    icon={UserCheck}
                    label={tr("speakerManager.assign", { count: selectedSegmentIds.length, name })}
                    disabled={readOnly}
                    onClick={() =>
                      void run({
                        type: "AssignSpeaker",
                        baseDocRevision: document.docRevision,
                        target: { kind: "segments", segmentIds: selectedSegmentIds },
                        speakerId: speaker.id,
                      })
                    }
                  />
                )}
                {voiceprint ? (
                  <button
                    type="button"
                    className={`${styles.state} ${styles.on}`}
                    title={tr("speakerManager.voiceprintOnTip")}
                    onClick={() => showVoiceprint(voiceprint.id)}
                  >
                    {tr("speakerManager.voiceprintOn")}
                  </button>
                ) : (
                  <button
                    type="button"
                    className={styles.state}
                    title={tr("speakerManager.voiceprintOffTip")}
                    disabled={readOnly || !storeReady || voiceprints?.working}
                    onClick={() => enroll(speaker)}
                  >
                    {tr("speakerManager.voiceprintOff")}
                  </button>
                )}
              </PersonRow>
            );
          })}
          {document.speakers.length === 0 && <li className={styles.empty}>{tr("speakerManager.empty")}</li>}
        </ul>
        <form className={styles.add} onSubmit={create}>
          <input
            ref={firstField}
            className={`${styles.field} ${styles.framed}`}
            value={newName}
            placeholder={tr("speakerManager.newName")}
            aria-label={tr("speakerManager.newName")}
            disabled={readOnly}
            onChange={(event) => setNewName(event.target.value)}
          />
          <Button type="submit" variant="primary" disabled={readOnly || !newName.trim()}>
            {tr("speakerManager.add")}
          </Button>
        </form>
        {unassigned > 0 && (
          <p className={styles.note}>{tr("speakerManager.unassigned", { count: unassigned })}</p>
        )}
      </section>
      <VoiceprintList
        voiceprints={voiceprints}
        document={document}
        activeSegmentId={activeSegmentId}
        readOnly={readOnly}
        opened={openedVoiceprint}
        onOpen={setOpenedVoiceprint}
        onCommand={onCommand}
        onEnroll={onEnroll}
      />
      {removing && (
        <ConfirmDialog
          title={tr("speakerManager.title")}
          body={tr("speakerManager.body")}
          details={[
            { label: tr("speakerManager.target"), text: tr("common.quoted", { text: removing.name }) },
            {
              label: tr("common.change"),
              text: tr("speakerManager.removeChange", { count: usage.get(removing.id) ?? 0 }),
            },
            { label: tr("speakerManager.undo"), text: tr("speakerManager.removeUndo") },
          ]}
          confirmLabel={tr("speakerManager.removeConfirm")}
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const speaker = removing;
            setRemoving(null);
            void run({
              type: "DeleteSpeaker",
              baseDocRevision: document.docRevision,
              speakerId: speaker.id,
            }).then(() => firstField.current?.focus());
          }}
        />
      )}
      {merge && (
        <ConfirmDialog
          title={tr("speakerManager.title2")}
          body={tr("speakerManager.body2")}
          details={[
            {
              label: tr("speakerManager.target"),
              text: tr("speakerManager.mergeTarget", { name: merge.source.name, name2: merge.target.name }),
            },
            {
              label: tr("common.change"),
              text: tr("speakerManager.mergeChange", {
                name: merge.source.name,
                count: usage.get(merge.source.id) ?? 0,
              }),
            },
            { label: tr("speakerManager.undo"), text: tr("speakerManager.mergeUndo") },
          ]}
          confirmLabel={tr("speakerManager.merge")}
          onCancel={() => setMerge(null)}
          onConfirm={() => {
            const { source, target } = merge;
            setMerge(null);
            void run({
              type: "MergeSpeakers",
              baseDocRevision: document.docRevision,
              sourceId: source.id,
              targetId: target.id,
            }).then(() => firstField.current?.focus());
          }}
        />
      )}
    </>
  );
}
