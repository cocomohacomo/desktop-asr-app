import type {
  Command,
  CommandResult,
  DocumentView,
  SpeakerView,
} from "@desktop-asr/contract";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { speakerUsage } from "../app/speakerUsage.ts";
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import styles from "./SpeakerManager.module.css";

export interface SpeakerManagerProps {
  document: DocumentView;
  readOnly: boolean;
  onCommand: (command: Command) => Promise<CommandResult>;
  onClose: () => void;
}

function SpeakerRow({
  speaker,
  others,
  usage,
  readOnly,
  onRename,
  onMerge,
}: {
  speaker: SpeakerView;
  others: SpeakerView[];
  usage: number;
  readOnly: boolean;
  onRename: (name: string) => Promise<boolean>;
  onMerge: (target: SpeakerView) => void;
}) {
  const [name, setName] = useState(speaker.name);
  useEffect(() => setName(speaker.name), [speaker.name]);
  const changed = name.trim() !== speaker.name;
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
      <span className={styles.usage}>{usage} 件の発話</span>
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
    </li>
  );
}

/** UX-05: 話者の作成・改名・統合。どれも 1 操作として元に戻せる。 */
export function SpeakerManager({
  document,
  readOnly,
  onCommand,
  onClose,
}: SpeakerManagerProps) {
  const [newName, setNewName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [merge, setMerge] = useState<{
    source: SpeakerView;
    target: SpeakerView;
  } | null>(null);
  const firstField = useRef<HTMLInputElement | null>(null);
  const usage = speakerUsage(document.segments);

  useEffect(() => {
    firstField.current?.focus();
  }, []);

  // 行が消えてフォーカスが外れても Esc で閉じられるよう、window で受ける。
  const mergeOpen = merge !== null;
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
          このプロジェクトの話者を作成・改名・統合します。どれも元に戻すで戻せます。声紋は変更しません。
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
              readOnly={readOnly}
              onRename={(name) =>
                run({ type: "RenameSpeaker", speakerId: speaker.id, name })
              }
              onMerge={(target) => setMerge({ source: speaker, target })}
            />
          ))}
          {document.speakers.length === 0 && (
            <li className={styles.empty}>話者はまだいません。</li>
          )}
        </ul>
        <p className={styles.note}>
          未割当の発話: {usage.get("") ?? 0} 件。割り当ては本文の左の欄で発話を選んで行います。
        </p>
        <div className={styles.actions}>
          <Button onClick={onClose}>閉じる（Esc）</Button>
        </div>
      </div>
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
