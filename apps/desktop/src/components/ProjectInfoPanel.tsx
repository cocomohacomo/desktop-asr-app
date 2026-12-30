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
import { tr } from "../i18n.ts";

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
    const next = JSON.parse(incoming) as ProjectMetadataView;
    const { recordedAt, recordedEndAt } = next;
    const before = JSON.parse(sent.current) as ProjectMetadataView;
    sent.current = incoming;
    // 録音の開始・終了で時刻だけが入ったときは、続けて打っている分を消さない。
    if (serialized({ ...before, recordedAt, recordedEndAt }) === incoming) {
      setDraft({ ...latest.current, recordedAt, recordedEndAt });
      return;
    }
    window.clearTimeout(timer.current);
    setDraft(next);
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
      {readOnly && <p className={styles.hint}>{tr("projectInfoPanel.text")}</p>}

      <section className={styles.section} aria-label={tr("projectInfoPanel.label")}>
        <h3 className={styles.heading}>{tr("projectInfoPanel.label")}</h3>
        <div className={styles.grid}>
          <div className={styles.full}>
            <LineField
              label={tr("projectInfoPanel.label2")}
              value={draft.title}
              placeholder={tr("projectInfoPanel.placeholder")}
              disabled={readOnly}
              onChange={(v) => set("title", v)}
            />
          </div>
          <LineField
            label={tr("projectInfoPanel.label3")}
            value={draft.author}
            disabled={readOnly}
            onChange={(v) => set("author", v)}
          />
          <label className={styles.field}>
            <span className={styles.label}>{tr("projectInfoPanel.text2")}</span>
            <span className={styles.inline}>
              <input
                className={styles.input}
                data-recorded-at=""
                value={draft.recordedAt?.replace("T", " ") ?? ""}
                placeholder={tr("projectInfoPanel.placeholder2")}
                aria-describedby="recorded-at-hint"
                disabled={readOnly}
                maxLength={META_LINE_MAX + 20}
                onChange={(e) => set("recordedAt", e.target.value)}
              />
              {!readOnly && (
                <Button
                  onClick={() => set("recordedAt", localTimestamp(new Date()))}
                >
                  {tr("projectInfoPanel.text3")}
                </Button>
              )}
            </span>
            {recordedClock(draft.recordedAt) === null && (
              <span id="recorded-at-hint" className={styles.hint}>
                {draft.recordedAt?.trim()
                  ? tr("projectInfoPanel.text4")
                  : tr("projectInfoPanel.text5")}
              </span>
            )}
          </label>
          <label className={styles.field}>
            <span className={styles.label}>{tr("projectMetadata.recordedEnd")}</span>
            <span className={styles.inline}>
              <input
                className={styles.input}
                data-recorded-end-at=""
                value={draft.recordedEndAt?.replace("T", " ") ?? ""}
                placeholder={tr("projectInfoPanel.placeholder2")}
                disabled={readOnly}
                maxLength={META_LINE_MAX + 20}
                onChange={(e) => set("recordedEndAt", e.target.value)}
              />
              {!readOnly && (
                <Button onClick={() => set("recordedEndAt", localTimestamp(new Date()))}>
                  {tr("projectInfoPanel.text3")}
                </Button>
              )}
            </span>
          </label>
          <LineField
            label={tr("common.location")}
            value={draft.location}
            disabled={readOnly}
            onChange={(v) => set("location", v)}
          />
          <div className={styles.field}>
            <span className={styles.label}>{tr("projectInfoPanel.text6")}</span>
            {readOnly ? (
              <span className={styles.static}>{draft.tags.join("、") || "—"}</span>
            ) : (
              <AliasInput
                value={draft.tags}
                label={tr("projectInfoPanel.text6")}
                placeholder={tr("projectInfoPanel.placeholder3")}
                onChange={(v) => set("tags", v)}
              />
            )}
          </div>
          <div className={`${styles.field} ${styles.full}`}>
            <span className={styles.label}>{tr("projectInfoPanel.text7")}</span>
            {readOnly ? (
              <span className={styles.static}>{draft.participants.join("、") || "—"}</span>
            ) : (
              <AliasInput
                value={draft.participants}
                label={tr("projectInfoPanel.text7")}
                placeholder={tr("projectInfoPanel.placeholder4")}
                onChange={(v) => set("participants", v)}
              />
            )}
          </div>
          <label className={`${styles.field} ${styles.full}`}>
            <span className={styles.label}>{tr("projectInfoPanel.text8")}</span>
            <textarea
              className={styles.textarea}
              rows={3}
              value={draft.description ?? ""}
              disabled={readOnly}
              maxLength={META_TEXT_MAX + 100}
              placeholder={tr("projectInfoPanel.placeholder5")}
              onChange={(e) => set("description", e.target.value)}
            />
          </label>
        </div>
      </section>

      <section className={styles.section} aria-label={tr("projectInfoPanel.label4")}>
        <h3 className={styles.heading}>{tr("projectInfoPanel.label4")}</h3>
        <p className={styles.hint}>
          {tr("projectInfoPanel.text9")}
        </p>
        {draft.custom.length > 0 && (
          <ul className={styles.customs}>
            {draft.custom.map((field, index) => (
              <li key={index} className={styles.custom}>
                <span className={styles.customHead}>
                  <input
                    className={styles.input}
                    aria-label={tr("projectInfoPanel.label5", { index: index + 1 })}
                    placeholder={tr("projectInfoPanel.placeholder6")}
                    value={field.key}
                    list="metadata-keys"
                    disabled={readOnly}
                    onChange={(e) => setField(index, { key: e.target.value })}
                  />
                  {!readOnly && (
                    <>
                      <IconButton
                        icon={ArrowUp}
                        label={tr("projectInfoPanel.label6")}
                        disabled={index === 0}
                        onClick={() => moveField(index, -1)}
                      />
                      <IconButton
                        icon={ArrowDown}
                        label={tr("projectInfoPanel.label7")}
                        disabled={index === draft.custom.length - 1}
                        onClick={() => moveField(index, 1)}
                      />
                      <IconButton
                        icon={Trash2}
                        label={tr("projectInfoPanel.label8")}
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
                  aria-label={tr("projectInfoPanel.label9", { index: index + 1 })}
                  placeholder={tr("projectInfoPanel.placeholder7")}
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
              {tr("projectInfoPanel.text10")}
            </Button>
            {unused.length > 0 && (
              <span className={styles.chips} aria-label={tr("projectInfoPanel.label10")}>
                {unused.slice(0, 12).map((k) => (
                  <span key={k} className={styles.chip}>
                    <button
                      type="button"
                      className={styles.chipAdd}
                      title={tr("projectInfoPanel.buttonTitle", { k })}
                      onClick={() => set("custom", [...draft.custom, { key: k, value: "" }])}
                    >
                      + {k}
                    </button>
                    <button
                      type="button"
                      className={styles.chipRemove}
                      aria-label={tr("projectInfoPanel.buttonLabel", { k })}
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
        <section className={styles.section} aria-label={tr("projectInfoPanel.label11")}>
          <h3 className={styles.heading}>{tr("projectInfoPanel.text11")}</h3>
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
