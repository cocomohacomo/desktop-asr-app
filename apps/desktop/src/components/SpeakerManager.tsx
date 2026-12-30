import { t } from "../locales/index.ts";
import type {
  Command,
  CommandResult,
  DocumentView,
  SpeakerView,
} from "@desktop-asr/contract";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { formatTalkTime, speakerTalkTime, speakerUsage } from "../app/speakerUsage.ts";
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import styles from "./SpeakerManager.module.css";

export interface SpeakerManagerProps {
  document: DocumentView;
  readOnly: boolean;
  onCommand: (command: Command) => Promise<CommandResult>;
  /** 本文で選んでいる発話（一覧から一括で割り当てる, UX-05）。 */
  selectedSegmentIds?: string[];
}

function SpeakerRow({
  speaker,
  others,
  usage,
  talk,
  readOnly,
  selectedCount,
  onRename,
  onRole,
  onMerge,
  onDelete,
  onAssign,
}: {
  speaker: SpeakerView;
  others: SpeakerView[];
  usage: number;
  /** 発言時間の表示（例「3分12秒・25%」）。 */
  talk?: string;
  readOnly: boolean;
  selectedCount: number;
  onRename: (name: string) => Promise<boolean>;
  onRole: (role: string) => void;
  onMerge: (target: SpeakerView) => void;
  onDelete: () => void;
  onAssign: () => void;
}) {
  const [name, setName] = useState(speaker.name);
  useEffect(() => setName(speaker.name), [speaker.name]);
  const changed = name.trim() !== speaker.name;
  const [role, setRole] = useState(speaker.role ?? "");
  useEffect(() => setRole(speaker.role ?? ""), [speaker.role]);
  const commitRole = () => {
    if ((role.trim() || null) !== (speaker.role ?? null)) onRole(role);
  };
  return (
    <li className={styles.row}>
      <form
        className={styles.rename}
        onSubmit={(event) => {
          event.preventDefault();
          if (changed) void onRename(name);
        }}
      >
        <input
          className={styles.input}
          value={name}
          aria-label={t("speakerManager.nameOf", { name: speaker.name })}
          disabled={readOnly}
          onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape" && changed) {
              // 入力中の名前だけを戻す。
              e.preventDefault();
              setName(speaker.name);
            }
          }}
        />
        {changed && (
          <Button type="submit" disabled={readOnly}>
            {t("speakerManager.rename")}
          </Button>
        )}
      </form>
      <input
        className={styles.role}
        value={role}
        placeholder={t("speakerManager.speakerRowPlaceholder")}
        aria-label={t("speakerManager.roleOf", { name: speaker.name })}
        disabled={readOnly}
        onChange={(e) => setRole(e.target.value)}
        onBlur={commitRole}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            commitRole();
          } else if (e.key === "Escape" && role !== (speaker.role ?? "")) {
            e.preventDefault();
            setRole(speaker.role ?? "");
          }
        }}
      />
      <span className={styles.usage} title={t("speakerManager.speakerRowTitle")}>
        {t("speakerManager.usage", { usage, talkTime: talk ? ` · ${talk}` : "" })}
      </span>
      {selectedCount > 0 && (
        <Button disabled={readOnly} onClick={onAssign}>
          {t("speakerManager.assignSelected", { selectedCount })}
        </Button>
      )}
      <select
        className={styles.select}
        aria-label={t("speakerManager.mergeTargetOf", { name: speaker.name })}
        value=""
        disabled={readOnly || others.length === 0}
        onChange={(e) => {
          const target = others.find((s) => s.id === e.target.value);
          if (target) onMerge(target);
        }}
      >
        <option value="">{t("speakerManager.mergeTarget")}</option>
        {others.map((other) => (
          <option key={other.id} value={other.id}>
            {other.name}
          </option>
        ))}
      </select>
      <Button disabled={readOnly} onClick={onDelete}>
        {t("common.delete")}
      </Button>
    </li>
  );
}

/** UX-05: 話者の作成・改名・統合・削除・役割・一括割当。どれも 1 操作として元に戻せる。 */
export function SpeakerManager({
  document,
  readOnly,
  onCommand,
  selectedSegmentIds = [],
}: SpeakerManagerProps) {
  const [newName, setNewName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [merge, setMerge] = useState<{
    source: SpeakerView;
    target: SpeakerView;
  } | null>(null);
  const [removing, setRemoving] = useState<SpeakerView | null>(null);
  const firstField = useRef<HTMLInputElement | null>(null);
  const usage = speakerUsage(document.segments);
  const talkTime = speakerTalkTime(document.segments);
  const talkTotal = [...talkTime.values()].reduce((a, b) => a + b, 0);
  const rate = document.audio?.sampleRate ?? 16_000;
  const talkLabel = (id: string) => {
    const samples = talkTime.get(id) ?? 0;
    if (samples <= 0) return undefined;
    const share = talkTotal > 0 ? Math.round((samples / talkTotal) * 100) : 0;
    return t("speakerManager.talkLabel", { samples: formatTalkTime(samples, rate), share });
  };

  const run = async (command: Command) => {
    const result = await onCommand(command);
    if (result.status === "rejected") {
      setError(result.message);
      return false;
    }
    setError(null);
    return true;
  };

  const create = (event: FormEvent) => {
    event.preventDefault();
    void run({ type: "CreateSpeaker", name: newName }).then((ok) => {
      if (ok) setNewName("");
    });
  };

  return (
    <>
        {error && (
          <p className={styles.error} role="alert">
            {error}
          </p>
        )}
        <form className={styles.create} onSubmit={create}>
          <input
            ref={firstField}
            className={styles.input}
            value={newName}
            placeholder={t("speakerManager.placeholder")}
            aria-label={t("speakerManager.placeholder")}
            disabled={readOnly}
            onChange={(e) => setNewName(e.target.value)}
          />
          <Button
            type="submit"
            variant="primary"
            disabled={readOnly || !newName.trim()}
          >
            {t("speakerManager.add")}
          </Button>
        </form>
        <ul className={styles.list} aria-label={t("speakerManager.ariaLabel")}>
          {document.speakers.map((speaker) => (
            <SpeakerRow
              key={speaker.id}
              speaker={speaker}
              others={document.speakers.filter((s) => s.id !== speaker.id)}
              usage={usage.get(speaker.id) ?? 0}
              talk={talkLabel(speaker.id)}
              readOnly={readOnly}
              selectedCount={selectedSegmentIds.length}
              onRename={(name) =>
                run({ type: "RenameSpeaker", speakerId: speaker.id, name })
              }
              onRole={(role) =>
                void run({
                  type: "SetSpeakerRole",
                  speakerId: speaker.id,
                  role: role.trim() || null,
                })
              }
              onMerge={(target) => setMerge({ source: speaker, target })}
              onDelete={() => setRemoving(speaker)}
              onAssign={() =>
                void run({
                  type: "AssignSpeaker",
                  baseDocRevision: document.docRevision,
                  target: { kind: "segments", segmentIds: selectedSegmentIds },
                  speakerId: speaker.id,
                })
              }
            />
          ))}
          {document.speakers.length === 0 && (
            <li className={styles.empty}>{t("speakerManager.empty")}</li>
          )}
        </ul>
        <p className={styles.note}>
          {t("speakerManager.unassignedHint", { usage: usage.get("") ?? 0 })}
        </p>
      {removing && (
        <ConfirmDialog
          title={t("speakerManager.deleteTitle")}
          body={t("speakerManager.deleteBody")}
          details={[
            { label: t("speakerManager.target"), text: t("speakerManager.quotedName", { name: removing.name }) },
            {
              label: t("speakerManager.change"),
              text: t("speakerManager.deleteChange", { usage: usage.get(removing.id) ?? 0 }),
            },
            {
              label: t("speakerManager.undo"),
              text: t("speakerManager.deleteUndo"),
            },
          ]}
          confirmLabel={t("common.delete")}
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
          title={t("speakerManager.mergeTitle")}
          body={t("speakerManager.mergeBody")}
          details={[
            {
              label: t("speakerManager.target"),
              text: t("speakerManager.mergeTargetText", { name: merge.source.name, target: merge.target.name }),
            },
            {
              label: t("speakerManager.change"),
              text: t("speakerManager.mergeChange", { name: merge.source.name, usage: usage.get(merge.source.id) ?? 0 }),
            },
            {
              label: t("speakerManager.undo"),
              text: t("speakerManager.mergeUndo"),
            },
          ]}
          confirmLabel={t("speakerManager.confirmLabel")}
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
