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
import { tr } from "../i18n.ts";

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
          aria-label={tr("speakerManager.speakerRowLabel", { name: speaker.name })}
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
            {tr("speakerManager.speakerRowText")}
          </Button>
        )}
      </form>
      <input
        className={styles.role}
        value={role}
        placeholder={tr("speakerManager.speakerRowPlaceholder")}
        aria-label={tr("speakerManager.speakerRowLabel2", { name: speaker.name })}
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
      <span className={styles.usage} title={tr("speakerManager.speakerRowTitle")}>
        {tr("speakerManager.speakerRowText2", { usage, value: talk ? ` · ${talk}` : "" })}
      </span>
      {selectedCount > 0 && (
        <Button disabled={readOnly} onClick={onAssign}>
          {tr("speakerManager.speakerRowText3", { selectedCount })}
        </Button>
      )}
      <select
        className={styles.select}
        aria-label={tr("speakerManager.speakerRowLabel3", { name: speaker.name })}
        value=""
        disabled={readOnly || others.length === 0}
        onChange={(e) => {
          const target = others.find((s) => s.id === e.target.value);
          if (target) onMerge(target);
        }}
      >
        <option value="">{tr("speakerManager.speakerRowText4")}</option>
        {others.map((other) => (
          <option key={other.id} value={other.id}>
            {other.name}
          </option>
        ))}
      </select>
      <Button disabled={readOnly} onClick={onDelete}>
        {tr("common.delete")}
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
    return `${formatTalkTime(samples, rate)}・${share}%`;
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
            placeholder={tr("speakerManager.placeholder")}
            aria-label={tr("speakerManager.placeholder")}
            disabled={readOnly}
            onChange={(e) => setNewName(e.target.value)}
          />
          <Button
            type="submit"
            variant="primary"
            disabled={readOnly || !newName.trim()}
          >
            {tr("speakerManager.text")}
          </Button>
        </form>
        <ul className={styles.list} aria-label={tr("speakerManager.label")}>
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
            <li className={styles.empty}>{tr("speakerManager.text2")}</li>
          )}
        </ul>
        <p className={styles.note}>
          {tr("speakerManager.text3", { count: usage.get("") ?? 0 })}
        </p>
      {removing && (
        <ConfirmDialog
          title={tr("speakerManager.title")}
          body={tr("speakerManager.body")}
          details={[
            { label: tr("speakerManager.label2"), text: tr("common.quoted", { text: removing.name }) },
            {
              label: tr("common.change"),
              text: tr("speakerManager.text4", { count: usage.get(removing.id) ?? 0 }),
            },
            {
              label: tr("speakerManager.label3"),
              text: tr("speakerManager.text5"),
            },
          ]}
          confirmLabel={tr("common.delete")}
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
              label: tr("speakerManager.label2"),
              text: tr("speakerManager.text6", { name: merge.source.name, name2: merge.target.name }),
            },
            {
              label: tr("common.change"),
              text: tr("speakerManager.text7", { name: merge.source.name, count: usage.get(merge.source.id) ?? 0 }),
            },
            {
              label: tr("speakerManager.label3"),
              text: tr("speakerManager.text8"),
            },
          ]}
          confirmLabel={tr("speakerManager.confirmLabel")}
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
