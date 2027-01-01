import type { AsrSettingsView, Command, CommandResult, DictionaryTerm, DictionaryView } from "@desktop-asr/contract";
import { useEffect, useMemo, useRef, useState } from "react";
import type { DocumentSession } from "../app/useDocumentSession.ts";
import { Button } from "./Button.tsx";
import { DictionaryTermRow } from "./DictionaryTermRow.tsx";
import styles from "./DictionaryPanel.module.css";
import rows from "./PersonRow.module.css";
import { DICTIONARY_TEXT_MAX } from "../app/limits.ts";
import { tr } from "../i18n.ts";

/** 一度に並べる語の数（多い辞書でも画面を重くしない。続きは絞り込みか辞書の画面で見る）。 */
const SHOWN_TERMS = 200;

/** 辞書の変更が、いつから文字起こしに効くか。 */
function applyNote(settings: AsrSettingsView | null): string {
  const apply = settings?.engine;
  switch (apply?.kind) {
    case "waitingForIdle":
      return tr("dictionaryPanel.applyWaiting");
    case "applying":
      return tr("dictionaryPanel.applying");
    case "failed":
      return tr("dictionaryPanel.applyFailed", { reason: apply.reason });
    default:
      return tr("dictionaryPanel.applied");
  }
}

/**
 * サイドメニューの辞書: 語の登録・変更・削除を、本文を見ながらその場で行う。録音・文字起こしの途中でも使える。
 * 分類・まとめての編集・CSV は辞書の画面で行う。
 */
export function DictionaryPanel({
  dictionaries,
  loaded,
  settings,
  projectReadOnly,
  run,
}: {
  dictionaries: readonly DictionaryView[];
  /** 最後に届いた、辞書の中の語。 */
  loaded: DocumentSession["dictionaryTerms"];
  settings: AsrSettingsView | null;
  /** 読み取り専用の文書（使う辞書を変えられない）。 */
  projectReadOnly: boolean;
  run: (command: Command) => Promise<CommandResult>;
}) {
  const [chosen, setChosen] = useState<string | null>(null);
  const [term, setTerm] = useState("");
  const [alias, setAlias] = useState("");
  const [query, setQuery] = useState("");
  const [error, setError] = useState<string | null>(null);
  /** 直している語。書き方を変えている途中は `next` でも見つけ、同じ行を開いたままにする。 */
  const [opened, setOpened] = useState<{ key: number; term: string; next?: string } | null>(null);
  const openCount = useRef(0);
  /** 消したばかりの語（取り消せる）。 */
  const [removed, setRemoved] = useState<{ dictionaryId: string; term: DictionaryTerm } | null>(null);
  const termRef = useRef<HTMLInputElement>(null);
  // 選んでいなければ、どの文書でも使う共通辞書。
  const dictionary =
    dictionaries.find((d) => d.id === chosen) ?? dictionaries.find((d) => d.common) ?? dictionaries[0];
  const id = dictionary?.id;
  const load = useRef(run);
  load.current = run;
  useEffect(() => {
    if (id) void load.current({ type: "RequestDictionaryTerms", dictionaryId: id });
  }, [id, dictionary?.termCount]);
  const terms = loaded && loaded.dictionaryId === id ? loaded.terms : null;
  // 足したばかりの語がすぐ見えるように、新しい順に並べる。
  const openTerm = opened && (terms?.some((t) => t.term === opened.term) ? opened.term : opened.next);
  const found = useMemo(() => {
    const q = query.trim().toLowerCase();
    return (terms ?? [])
      .filter((t) => !q || t.term === openTerm || [t.term, t.reading ?? "", ...t.aliases].some((s) => s.toLowerCase().includes(q)))
      .reverse();
  }, [terms, query, openTerm]);
  if (!dictionary) return <p className={rows.note}>{tr("dictionaryPanel.text")}</p>;

  const send = async (command: Command) => {
    const result = await run(command);
    setError(result.status === "rejected" ? result.message : null);
    return result.status === "accepted";
  };
  /** 1 語を替える。書き方が変わっても、直している行を閉じない。 */
  const save = async (original: string, next: DictionaryTerm) => {
    setOpened((now) => (now?.term === original ? { ...now, next: next.term } : now));
    const ok = await send({ type: "UpdateDictionaryTerm", dictionaryId: dictionary.id, original, term: next });
    setOpened((now) =>
      now?.term === original ? { key: now.key, term: ok ? next.term : original } : now,
    );
    return ok;
  };
  const active = settings?.projectDictionaries.map((d) => d.id) ?? [];
  const unused = settings !== null && !dictionary.common && !active.includes(dictionary.id);

  return (
    <>
      <label className={styles.field}>
        <span>{tr("common.dictionary")}</span>
        <select
          value={dictionary.id}
          onChange={(e) => {
            setChosen(e.target.value);
            setOpened(null);
            setError(null);
          }}
        >
          {dictionaries.map((d) => (
            <option key={d.id} value={d.id}>
              {tr("dictionaryPanel.text2", { name: d.name, termCount: d.termCount })}
            </option>
          ))}
        </select>
      </label>
      {unused ? (
        <div className={styles.status}>
          <span>{tr("dictionaryPanel.unused")}</span>
          <Button
            disabled={projectReadOnly}
            onClick={() => void send({ type: "SetProjectDictionaries", dictionaryIds: [...active, dictionary.id] })}
          >
            {tr("dictionaryPanel.use")}
          </Button>
        </div>
      ) : (
        <p className={styles.status} role="status">
          {applyNote(settings)}
        </p>
      )}
      <p className={rows.note}>{tr("dictionaryPanel.scope")}</p>
      <form
        className={styles.add}
        onSubmit={(event) => {
          event.preventDefault();
          void send({
            type: "AddDictionaryTerm",
            dictionaryId: dictionary.id,
            term: term.trim(),
            alias: alias.trim() || null,
          }).then((ok) => {
            if (!ok) return;
            setTerm("");
            setAlias("");
            termRef.current?.focus();
          });
        }}
      >
        <label className={styles.field}>
          <span>{tr("dictionaryPanel.text3")}</span>
          <input ref={termRef} value={term} maxLength={DICTIONARY_TEXT_MAX} onChange={(e) => setTerm(e.target.value)} />
        </label>
        <label className={styles.field}>
          <span>{tr("dictionaryPanel.text4")}</span>
          <input value={alias} maxLength={DICTIONARY_TEXT_MAX} onChange={(e) => setAlias(e.target.value)} />
        </label>
        <Button type="submit" variant="primary" disabled={!term.trim()}>
          {tr("dictionaryPanel.text5")}
        </Button>
      </form>
      {error && (
        <p className={rows.error} role="alert">
          {error}
        </p>
      )}
      {removed && removed.dictionaryId === dictionary.id && (
        <div className={styles.status} role="status">
          <span>{tr("dictionaryPanel.removed", { term: removed.term.term })}</span>
          <Button
            onClick={() =>
              void send({
                type: "UpdateDictionaryTerm",
                dictionaryId: removed.dictionaryId,
                original: null,
                term: removed.term,
              }).then((ok) => {
                if (ok) setRemoved(null);
              })
            }
          >
            {tr("common.undo")}
          </Button>
        </div>
      )}
      <input
        className={styles.search}
        type="search"
        value={query}
        placeholder={tr("dictionaryPanel.searchPlaceholder")}
        aria-label={tr("dictionaryPanel.searchPlaceholder")}
        onChange={(e) => setQuery(e.target.value)}
      />
      <ul className={styles.terms} aria-label={tr("dictionaryPanel.label")}>
        {found.slice(0, SHOWN_TERMS).map((t) => (
          <DictionaryTermRow
            key={opened && openTerm === t.term ? `open:${opened.key}` : `term:${t.term}`}
            term={t}
            open={openTerm === t.term}
            onToggle={() => {
              openCount.current += 1;
              setOpened(openTerm === t.term ? null : { key: openCount.current, term: t.term });
            }}
            onDelete={() => {
              void send({ type: "DeleteDictionaryTerm", dictionaryId: dictionary.id, term: t.term }).then((ok) => {
                if (ok) setRemoved({ dictionaryId: dictionary.id, term: t });
              });
            }}
            onSave={save}
          />
        ))}
        {terms === null && <li className={rows.empty}>{tr("common.loading")}</li>}
        {terms !== null && found.length === 0 && (
          <li className={rows.empty}>
            {terms.length === 0 ? tr("dictionaryPanel.text7") : tr("dictionaryPanel.text8")}
          </li>
        )}
        {found.length > SHOWN_TERMS && (
          <li className={rows.empty}>{tr("dictionaryPanel.text9", { count: found.length - SHOWN_TERMS })}</li>
        )}
      </ul>
    </>
  );
}
