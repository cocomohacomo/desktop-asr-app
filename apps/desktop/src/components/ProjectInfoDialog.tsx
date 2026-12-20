import type {
  CommandResult,
  MetadataFieldView,
  ProjectMetadataView,
} from "@desktop-asr/contract";
import { ArrowDown, ArrowUp, Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import {
  META_LINE_MAX,
  META_TEXT_MAX,
  metadataProblem,
  rememberMetadataKeys,
  saveMetadataKeys,
  savedMetadataKeys,
  tidyMetadata,
} from "../app/projectMetadata.ts";
import { AliasInput } from "./AliasInput.tsx";
import { Button } from "./Button.tsx";
import { DialogWindow } from "./DialogWindow.tsx";
import { IconButton } from "./IconButton.tsx";
import styles from "./ProjectInfoDialog.module.css";

export interface ProjectInfoDialogProps {
  metadata: ProjectMetadataView;
  /** 変えられない情報（ファイル・作成日時・音声など）。 */
  facts: { label: string; value: string }[];
  readOnly?: boolean;
  onSave: (metadata: ProjectMetadataView) => Promise<CommandResult>;
  onClose: () => void;
}

/** 1 行の入力欄。 */
function LineField({
  label,
  value,
  placeholder,
  disabled,
  autoFocus,
  onChange,
}: {
  label: string;
  value: string | null;
  placeholder?: string;
  disabled?: boolean;
  autoFocus?: boolean;
  onChange: (value: string) => void;
}) {
  return (
    <label className={styles.field}>
      <span className={styles.label}>{label}</span>
      <input
        className={styles.input}
        value={value ?? ""}
        placeholder={placeholder}
        disabled={disabled}
        maxLength={META_LINE_MAX + 20}
        data-autofocus={autoFocus ? "" : undefined}
        onChange={(e) => onChange(e.target.value)}
      />
    </label>
  );
}

/**
 * プロジェクト情報（.vdoc に保存するメタ情報）。基本メタ情報・ユーザー定義の項目を直し、
 * 変えられない情報を見せる。保存は `SetProjectMetadata`（プロジェクトの変更として未保存になる）。
 */
export function ProjectInfoDialog({
  metadata,
  facts,
  readOnly = false,
  onSave,
  onClose,
}: ProjectInfoDialogProps) {
  const [draft, setDraft] = useState<ProjectMetadataView>(() => structuredClone(metadata));
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [keys, setKeys] = useState<string[]>(savedMetadataKeys);
  const problem = metadataProblem(draft);
  const changed = JSON.stringify(tidyMetadata(draft)) !== JSON.stringify(tidyMetadata(metadata));

  const set = <K extends keyof ProjectMetadataView>(key: K, value: ProjectMetadataView[K]) => {
    setError(null);
    setDraft((d) => ({ ...d, [key]: value }));
  };
  const setField = (index: number, patch: Partial<MetadataFieldView>) =>
    set(
      "custom",
      draft.custom.map((f, i) => (i === index ? { ...f, ...patch } : f)),
    );
  const moveField = (index: number, by: number) => {
    const next = [...draft.custom];
    const [item] = next.splice(index, 1);
    if (!item) return;
    next.splice(index + by, 0, item);
    set("custom", next);
  };
  // 登録した項目名のうち、まだ入れていないもの。
  const unused = keys.filter((k) => !draft.custom.some((f) => f.key.trim() === k));

  const save = async () => {
    if (problem || busy) return;
    const tidy = tidyMetadata(draft);
    setBusy(true);
    try {
      const result = await onSave(tidy);
      if (result.status === "accepted") {
        setKeys(rememberMetadataKeys(tidy.custom));
        onClose();
      } else {
        setError(result.status === "rejected" ? result.message : "保存できませんでした。");
      }
    } finally {
      setBusy(false);
    }
  };

  return (
    <DialogWindow
      title="プロジェクト情報"
      wide
      onClose={onClose}
      footer={
        <>
          {(error ?? problem) && (
            <span className={styles.problem} role="alert">
              {error ?? problem}
            </span>
          )}
          <span className={styles.spacer} />
          <Button onClick={onClose}>{readOnly ? "閉じる" : "キャンセル"}</Button>
          {!readOnly && (
            <Button
              variant="primary"
              disabled={!changed || Boolean(problem) || busy}
              onClick={() => void save()}
            >
              適用
            </Button>
          )}
        </>
      }
    >
      <p className={styles.hint}>
        .vdoc に保存する情報です。適用するとプロジェクトが未保存になり、次の保存でファイルに書き込みます。
        {readOnly && " 読み取り専用のため変更できません。"}
      </p>

      <section className={styles.section} aria-label="基本情報">
        <h3 className={styles.heading}>基本情報</h3>
        <div className={styles.grid}>
          <div className={styles.full}>
            <LineField
              label="題名"
              value={draft.title}
              placeholder="例: 12 月定例会議（ファイル名とは別に付けられます）"
              disabled={readOnly}
              autoFocus
              onChange={(v) => set("title", v)}
            />
          </div>
          <LineField
            label="作成者・担当者"
            value={draft.author}
            disabled={readOnly}
            onChange={(v) => set("author", v)}
          />
          <label className={styles.field}>
            <span className={styles.label}>収録日時</span>
            <span className={styles.inline}>
              <input
                className={styles.input}
                value={draft.recordedAt ?? ""}
                placeholder="例: 2026-12-01T10:00"
                disabled={readOnly}
                maxLength={META_LINE_MAX + 20}
                onChange={(e) => set("recordedAt", e.target.value)}
              />
              {!readOnly && (
                <Button
                  onClick={() => {
                    const now = new Date();
                    const local = new Date(now.getTime() - now.getTimezoneOffset() * 60_000);
                    set("recordedAt", local.toISOString().slice(0, 16));
                  }}
                >
                  今
                </Button>
              )}
            </span>
          </label>
          <LineField
            label="場所"
            value={draft.location}
            disabled={readOnly}
            onChange={(v) => set("location", v)}
          />
          <div className={styles.field}>
            <span className={styles.label}>タグ</span>
            {readOnly ? (
              <span className={styles.static}>{draft.tags.join("、") || "—"}</span>
            ) : (
              <AliasInput
                value={draft.tags}
                label="タグ"
                placeholder="Enter で追加（例: 会議）"
                onChange={(v) => set("tags", v)}
              />
            )}
          </div>
          <div className={`${styles.field} ${styles.full}`}>
            <span className={styles.label}>参加者</span>
            {readOnly ? (
              <span className={styles.static}>{draft.participants.join("、") || "—"}</span>
            ) : (
              <AliasInput
                value={draft.participants}
                label="参加者"
                placeholder="Enter で追加（話者の名前とは別に記録します）"
                onChange={(v) => set("participants", v)}
              />
            )}
          </div>
          <label className={`${styles.field} ${styles.full}`}>
            <span className={styles.label}>説明</span>
            <textarea
              className={styles.textarea}
              rows={3}
              value={draft.description ?? ""}
              disabled={readOnly}
              maxLength={META_TEXT_MAX + 100}
              placeholder="概要・議題・注意点など"
              onChange={(e) => set("description", e.target.value)}
            />
          </label>
        </div>
      </section>

      <section className={styles.section} aria-label="ユーザー定義の項目">
        <h3 className={styles.heading}>ユーザー定義の項目</h3>
        <p className={styles.hint}>
          案件番号・部署・機密区分など、自由に項目を足せます。使った項目名は登録され、次のプロジェクトで候補に出ます。
        </p>
        {draft.custom.length > 0 && (
          <table className={styles.table}>
            <thead>
              <tr>
                <th scope="col">項目名</th>
                <th scope="col">値</th>
                {!readOnly && <th scope="col" className={styles.ops}>操作</th>}
              </tr>
            </thead>
            <tbody>
              {draft.custom.map((field, index) => (
                <tr key={index}>
                  <td>
                    <input
                      className={styles.input}
                      aria-label={`項目名 ${index + 1}`}
                      value={field.key}
                      list="metadata-keys"
                      disabled={readOnly}
                      onChange={(e) => setField(index, { key: e.target.value })}
                    />
                  </td>
                  <td>
                    <input
                      className={styles.input}
                      aria-label={`値 ${index + 1}`}
                      value={field.value}
                      disabled={readOnly}
                      onChange={(e) => setField(index, { value: e.target.value })}
                    />
                  </td>
                  {!readOnly && (
                    <td className={styles.ops}>
                      <IconButton
                        icon={ArrowUp}
                        label="上へ"
                        disabled={index === 0}
                        onClick={() => moveField(index, -1)}
                      />
                      <IconButton
                        icon={ArrowDown}
                        label="下へ"
                        disabled={index === draft.custom.length - 1}
                        onClick={() => moveField(index, 1)}
                      />
                      <IconButton
                        icon={Trash2}
                        label="項目を外す"
                        onClick={() =>
                          set(
                            "custom",
                            draft.custom.filter((_, i) => i !== index),
                          )
                        }
                      />
                    </td>
                  )}
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <datalist id="metadata-keys">
          {unused.map((k) => (
            <option key={k} value={k} />
          ))}
        </datalist>
        {!readOnly && (
          <div className={styles.inline}>
            <Button onClick={() => set("custom", [...draft.custom, { key: "", value: "" }])}>
              <Plus size={14} aria-hidden="true" />
              項目を追加
            </Button>
            {unused.length > 0 && (
              <span className={styles.chips} aria-label="登録した項目名">
                {unused.slice(0, 12).map((k) => (
                  <span key={k} className={styles.chip}>
                    <button
                      type="button"
                      className={styles.chipAdd}
                      title={`「${k}」を足す`}
                      onClick={() => set("custom", [...draft.custom, { key: k, value: "" }])}
                    >
                      + {k}
                    </button>
                    <button
                      type="button"
                      className={styles.chipRemove}
                      aria-label={`登録した項目名「${k}」を消す`}
                      onClick={() => setKeys(saveMetadataKeys(keys.filter((x) => x !== k)))}
                    >
                      ×
                    </button>
                  </span>
                ))}
              </span>
            )}
          </div>
        )}
      </section>

      {facts.length > 0 && (
        <section className={styles.section} aria-label="ファイルの情報">
          <h3 className={styles.heading}>ファイルの情報（自動）</h3>
          <dl className={styles.facts}>
            {facts.map((f) => (
              <div key={f.label} className={styles.fact}>
                <dt>{f.label}</dt>
                <dd title={f.value}>{f.value}</dd>
              </div>
            ))}
          </dl>
        </section>
      )}
    </DialogWindow>
  );
}
