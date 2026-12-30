import { t } from "../locales/index.ts";
import type {
  CommandResult,
  MetadataFieldView,
  ProjectMetadataView,
} from "@desktop-asr/contract";
import { ArrowDown, ArrowUp, Plus, Trash2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import {
  META_LINE_MAX,
  META_TEXT_MAX,
  localTimestamp,
  metadataProblem,
  recordedClock,
  rememberMetadataKeys,
  saveMetadataKeys,
  savedMetadataKeys,
  tidyMetadata,
} from "../app/projectMetadata.ts";
import { AliasInput } from "./AliasInput.tsx";
import { Button } from "./Button.tsx";
import { IconButton } from "./IconButton.tsx";
import styles from "./ProjectInfoPanel.module.css";

export interface ProjectInfoPanelProps {
  metadata: ProjectMetadataView;
  /** 変えられない情報（ファイル・作成日時・音声など）。 */
  facts: { label: string; value: string }[];
  readOnly?: boolean;
  onSave: (metadata: ProjectMetadataView) => Promise<CommandResult>;
}

const serialized = (metadata: ProjectMetadataView) => JSON.stringify(tidyMetadata(metadata));

/** 1 行の入力欄。 */
function LineField({
  label,
  value,
  placeholder,
  disabled,
  onChange,
}: {
  label: string;
  value: string | null;
  placeholder?: string;
  disabled?: boolean;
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
        onChange={(e) => onChange(e.target.value)}
      />
    </label>
  );
}

/** 打ち終わってから文書へ入れるまでの間（ms）。 */
const COMMIT_DELAY = 800;

/**
 * サイドメニューの文書情報（.vdoc に保存するメタ情報）。基本の情報・ユーザー定義の項目を直し、
 * 変えられない情報を見せる。欄を離れるか、少し手を止めると文書に入り（`SetProjectMetadata`）、文書が未保存になる。
 */
export function ProjectInfoPanel({
  metadata,
  facts,
  readOnly = false,
  onSave,
}: ProjectInfoPanelProps) {
  const [draft, setDraftState] = useState<ProjectMetadataView>(() => structuredClone(metadata));
  const [error, setError] = useState<string | null>(null);
  const [keys, setKeys] = useState<string[]>(savedMetadataKeys);
  /** 描画を待たずに読む、最新の入力。 */
  const latest = useRef(draft);
  /** 最後に文書へ送った（か文書から受け取った）値。 */
  const sent = useRef(serialized(metadata));
  /** 送って、まだ文書から戻ってきていない値。 */
  const echoes = useRef<string[]>([]);
  const timer = useRef<number | undefined>(undefined);
  const problem = metadataProblem(draft);

  const setDraft = (next: ProjectMetadataView) => {
    latest.current = next;
    setDraftState(next);
  };
  const commit = () => {
    window.clearTimeout(timer.current);
    const tidy = tidyMetadata(latest.current);
    const value = serialized(tidy);
    if (readOnly || value === sent.current || metadataProblem(latest.current)) return;
    const before = sent.current;
    sent.current = value;
    echoes.current.push(value);
    void onSave(tidy).then((result) => {
      if (result.status !== "rejected") return setError(null);
      echoes.current = echoes.current.filter((v) => v !== value);
      // 断られたら、次に欄を離れたときにもう一度送る。
      if (sent.current === value) sent.current = before;
      setError(result.message);
    });
  };
  const commitRef = useRef(commit);
  commitRef.current = commit;
  // 打っている途中でパネルを閉じても失わない。
  useEffect(() => () => commitRef.current(), []);
  // ほかの文書を開いた・別の所で変わったときは、その値に合わせる。
  const incoming = serialized(metadata);
  useEffect(() => {
    const echo = echoes.current.indexOf(incoming);
    // 自分の送った値が戻っただけなら、続けて打っている分を消さない。
    if (echo >= 0) echoes.current.splice(0, echo + 1);
    if (echo >= 0 || incoming === sent.current) return;
    window.clearTimeout(timer.current);
    sent.current = incoming;
    setDraft(JSON.parse(incoming) as ProjectMetadataView);
  }, [incoming]);

  const set = <K extends keyof ProjectMetadataView>(key: K, value: ProjectMetadataView[K]) => {
    setError(null);
    setDraft({ ...latest.current, [key]: value });
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => commitRef.current(), COMMIT_DELAY);
  };
  const setField = (index: number, patch: Partial<MetadataFieldView>) =>
    set(
      "custom",
      latest.current.custom.map((f, i) => (i === index ? { ...f, ...patch } : f)),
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

  return (
    <div
      className={styles.panel}
      onBlur={() => {
        commit();
        if (!metadataProblem(latest.current)) {
          setKeys(rememberMetadataKeys(tidyMetadata(latest.current).custom));
        }
      }}
      onKeyDown={(event) => {
        // 保存・終了などのキーより先に、打った分を文書へ入れる。
        if (event.ctrlKey || event.metaKey || event.altKey) commit();
      }}
    >
      {(error ?? problem) && (
        <p className={styles.problem} role="alert">
          {error ?? problem}
        </p>
      )}
      {readOnly && <p className={styles.hint}>{t("projectInfoPanel.readOnly")}</p>}

      <section className={styles.section} aria-label={t("projectInfoPanel.basics")}>
        <h3 className={styles.heading}>{t("projectInfoPanel.basics")}</h3>
        <div className={styles.grid}>
          <div className={styles.full}>
            <LineField
              label={t("projectInfoPanel.title")}
              value={draft.title}
              placeholder={t("projectInfoPanel.titlePlaceholder")}
              disabled={readOnly}
              onChange={(v) => set("title", v)}
            />
          </div>
          <LineField
            label={t("projectInfoPanel.author")}
            value={draft.author}
            disabled={readOnly}
            onChange={(v) => set("author", v)}
          />
          <label className={styles.field}>
            <span className={styles.label}>{t("projectInfoPanel.recordedAt")}</span>
            <span className={styles.inline}>
              <input
                className={styles.input}
                data-recorded-at=""
                value={draft.recordedAt?.replace("T", " ") ?? ""}
                placeholder={t("projectInfoPanel.recordedAtPlaceholder")}
                aria-describedby="recorded-at-hint"
                disabled={readOnly}
                maxLength={META_LINE_MAX + 20}
                onChange={(e) => set("recordedAt", e.target.value)}
              />
              {!readOnly && (
                <Button
                  onClick={() => set("recordedAt", localTimestamp(new Date()))}
                >
                  {t("projectInfoPanel.now")}
                </Button>
              )}
            </span>
            {recordedClock(draft.recordedAt) === null && (
              <span id="recorded-at-hint" className={styles.hint}>
                {draft.recordedAt?.trim()
                  ? t("projectInfoPanel.recordedAtInvalid")
                  : t("projectInfoPanel.recordedAtHint")}
              </span>
            )}
          </label>
          <LineField
            label={t("projectInfoPanel.location")}
            value={draft.location}
            disabled={readOnly}
            onChange={(v) => set("location", v)}
          />
          <div className={styles.field}>
            <span className={styles.label}>{t("projectInfoPanel.tags")}</span>
            {readOnly ? (
              <span className={styles.static}>{draft.tags.join(t("common.listSeparator")) || "—"}</span>
            ) : (
              <AliasInput
                value={draft.tags}
                label={t("projectInfoPanel.tags")}
                placeholder={t("projectInfoPanel.tagsPlaceholder")}
                onChange={(v) => set("tags", v)}
              />
            )}
          </div>
          <div className={`${styles.field} ${styles.full}`}>
            <span className={styles.label}>{t("projectInfoPanel.participants")}</span>
            {readOnly ? (
              <span className={styles.static}>{draft.participants.join(t("common.listSeparator")) || "—"}</span>
            ) : (
              <AliasInput
                value={draft.participants}
                label={t("projectInfoPanel.participants")}
                placeholder={t("projectInfoPanel.participantsPlaceholder")}
                onChange={(v) => set("participants", v)}
              />
            )}
          </div>
          <label className={`${styles.field} ${styles.full}`}>
            <span className={styles.label}>{t("projectInfoPanel.description")}</span>
            <textarea
              className={styles.textarea}
              rows={3}
              value={draft.description ?? ""}
              disabled={readOnly}
              maxLength={META_TEXT_MAX + 100}
              placeholder={t("projectInfoPanel.descriptionPlaceholder")}
              onChange={(e) => set("description", e.target.value)}
            />
          </label>
        </div>
      </section>

      <section className={styles.section} aria-label={t("projectInfoPanel.customItems")}>
        <h3 className={styles.heading}>{t("projectInfoPanel.customItems")}</h3>
        <p className={styles.hint}>
          {t("projectInfoPanel.customHint")}
        </p>
        {draft.custom.length > 0 && (
          <ul className={styles.customs}>
            {draft.custom.map((field, index) => (
              <li key={index} className={styles.custom}>
                <span className={styles.customHead}>
                  <input
                    className={styles.input}
                    aria-label={t("projectInfoPanel.itemName", { row: index + 1 })}
                    placeholder={t("projectInfoPanel.itemNamePlaceholder")}
                    value={field.key}
                    list="metadata-keys"
                    disabled={readOnly}
                    onChange={(e) => setField(index, { key: e.target.value })}
                  />
                  {!readOnly && (
                    <>
                      <IconButton
                        icon={ArrowUp}
                        label={t("projectInfoPanel.moveUp")}
                        disabled={index === 0}
                        onClick={() => moveField(index, -1)}
                      />
                      <IconButton
                        icon={ArrowDown}
                        label={t("projectInfoPanel.moveDown")}
                        disabled={index === draft.custom.length - 1}
                        onClick={() => moveField(index, 1)}
                      />
                      <IconButton
                        icon={Trash2}
                        label={t("projectInfoPanel.removeItem")}
                        onClick={() =>
                          set(
                            "custom",
                            draft.custom.filter((_, i) => i !== index),
                          )
                        }
                      />
                    </>
                  )}
                </span>
                <input
                  className={styles.input}
                  aria-label={t("projectInfoPanel.itemValue", { row: index + 1 })}
                  placeholder={t("projectInfoPanel.valuePlaceholder")}
                  value={field.value}
                  disabled={readOnly}
                  onChange={(e) => setField(index, { value: e.target.value })}
                />
              </li>
            ))}
          </ul>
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
              {t("projectInfoPanel.addItem")}
            </Button>
            {unused.length > 0 && (
              <span className={styles.chips} aria-label={t("projectInfoPanel.savedNames")}>
                {unused.slice(0, 12).map((k) => (
                  <span key={k} className={styles.chip}>
                    <button
                      type="button"
                      className={styles.chipAdd}
                      title={t("projectInfoPanel.addSavedName", { k })}
                      onClick={() => set("custom", [...draft.custom, { key: k, value: "" }])}
                    >
                      + {k}
                    </button>
                    <button
                      type="button"
                      className={styles.chipRemove}
                      aria-label={t("projectInfoPanel.forgetName", { k })}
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
        <section className={styles.section} aria-label={t("projectInfoPanel.fileInfo")}>
          <h3 className={styles.heading}>{t("projectInfoPanel.fileInfoAuto")}</h3>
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
    </div>
  );
}
