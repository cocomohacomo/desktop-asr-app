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
  onClose: () => void;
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
          aria-label={`${speaker.name} の名前`}
          disabled={readOnly}
          onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape" && changed) {
              // 入力中の名前だけを戻し、ダイアログは閉じない。
              e.preventDefault();
              setName(speaker.name);
            }
          }}
        />
        <Button type="submit" disabled={readOnly || !changed}>
          名前を変更
        </Button>
      </form>
      <input
        className={styles.role}
        value={role}
        placeholder="役割（司会など）"
        aria-label={`${speaker.name} の役割`}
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
      <span className={styles.usage} title="発言時間（話者が混ざる発話は文字数の割合で分けます）">
        {usage} 件の発話{talk ? ` · ${talk}` : ""}
      </span>
      {selectedCount > 0 && (
        <Button disabled={readOnly} onClick={onAssign}>
          選択中の {selectedCount} 件に割り当て
        </Button>
      )}
      <select
        className={styles.select}
        aria-label={`${speaker.name} を統合する先`}
        value=""
        disabled={readOnly || others.length === 0}
        onChange={(e) => {
          const target = others.find((s) => s.id === e.target.value);
          if (target) onMerge(target);
        }}
      >
        <option value="">統合先…</option>
        {others.map((other) => (
          <option key={other.id} value={other.id}>
            {other.name}
          </option>
        ))}
      </select>
      <Button disabled={readOnly} onClick={onDelete}>
        削除
      </Button>
    </li>
  );
}

/** UX-05: 話者の作成・改名・統合・削除・役割・一括割当。どれも 1 操作として元に戻せる。 */
export function SpeakerManager({
  document,
  readOnly,
  onCommand,
  onClose,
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

  useEffect(() => {
    firstField.current?.focus();
  }, []);

  // 行が消えてフォーカスが外れても Esc で閉じられるよう、window で受ける。
  const mergeOpen = merge !== null || removing !== null;
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || mergeOpen || event.defaultPrevented) return;
      event.preventDefault();
      onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [mergeOpen, onClose]);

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
    <div className={styles.backdrop} role="presentation">
      <div
        className={styles.dialog}
        role="dialog"
        aria-modal="true"
        aria-labelledby="speaker-manager-title"
      >
        <h2 id="speaker-manager-title" className={styles.title}>
          話者の管理
        </h2>
        <p className={styles.lead}>
          このプロジェクトの話者を作成・改名・統合・削除し、役割を付けます。どれも元に戻すで戻せます。声紋は変更しません。
        </p>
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
            placeholder="新しい話者の名前"
            aria-label="新しい話者の名前"
            disabled={readOnly}
            onChange={(e) => setNewName(e.target.value)}
          />
          <Button
            type="submit"
            variant="primary"
            disabled={readOnly || !newName.trim()}
          >
            話者を追加
          </Button>
        </form>
        <ul className={styles.list} aria-label="話者の一覧">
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
            <li className={styles.empty}>話者はまだいません。</li>
          )}
        </ul>
        <p className={styles.note}>
          未割当の発話: {usage.get("") ?? 0}{" "}
          件。本文の左の欄で発話を選ぶと、ここから一括で割り当てられます（1
          操作で元に戻せます）。
        </p>
        <div className={styles.actions}>
          <Button onClick={onClose}>閉じる（Esc）</Button>
        </div>
      </div>
      {removing && (
        <ConfirmDialog
          title="話者を削除"
          body="一覧から外し、この話者の発話を未割当に戻します。"
          details={[
            { label: "対象", text: `「${removing.name}」` },
            {
              label: "変更",
              text: `発話 ${usage.get(removing.id) ?? 0} 件の話者を未割当に戻します。本文と時刻は変えません。`,
            },
            {
              label: "取り消し",
              text: "削除は1操作として元に戻せます。声紋は削除しません。",
            },
          ]}
          confirmLabel="削除"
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
          title="2件の話者を統合"
          body="残す話者と、参照が変わる範囲を確認してください。"
          details={[
            {
              label: "対象",
              text: `「${merge.source.name}」→「${merge.target.name}」へ統合`,
            },
            {
              label: "変更",
              text: `「${merge.source.name}」の発話 ${usage.get(merge.source.id) ?? 0} 件の話者を付け替え、一覧から外します。本文と時刻は変えません。`,
            },
            {
              label: "取り消し",
              text: "統合は1操作として元に戻せます。声紋は削除しません。",
            },
          ]}
          confirmLabel="統合"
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
    </div>
  );
}
