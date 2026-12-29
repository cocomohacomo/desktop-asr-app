import type { Command, CommandResult, DictionaryView } from "@desktop-asr/contract";
import { useEffect, useMemo, useRef, useState } from "react";
import type { DocumentSession } from "../app/useDocumentSession.ts";
import { Button } from "./Button.tsx";
import styles from "./DictionaryPanel.module.css";

/** 一度に並べる語の数（多い辞書でも画面を重くしない。続きは絞り込みか辞書の画面で見る）。 */
const SHOWN_TERMS = 200;

/** 右のパネルの辞書: 語を足し、登録済みの語を確かめる。細かい編集は辞書の画面で行う。 */
export function DictionaryPanel({
  dictionaries,
  loaded,
  run,
  onOpenLibrary,
}: {
  dictionaries: readonly DictionaryView[];
  /** 最後に届いた、辞書の中の語。 */
  loaded: DocumentSession["dictionaryTerms"];
  run: (command: Command) => Promise<CommandResult>;
  onOpenLibrary: () => void;
}) {
  const [chosen, setChosen] = useState<string | null>(null);
  const [term, setTerm] = useState("");
  const [alias, setAlias] = useState("");
  const [query, setQuery] = useState("");
  const [error, setError] = useState<string | null>(null);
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
  const found = useMemo(() => {
    const q = query.trim().toLowerCase();
    return (terms ?? []).filter(
      (t) => !q || [t.term, t.reading ?? "", ...t.aliases].some((s) => s.toLowerCase().includes(q)),
    );
  }, [terms, query]);
  if (!dictionary) return <p className={styles.note}>辞書がまだありません。</p>;
  return (
    <>
      <label className={styles.field}>
        <span>辞書</span>
        <select value={dictionary.id} onChange={(e) => setChosen(e.target.value)}>
          {dictionaries.map((d) => (
            <option key={d.id} value={d.id}>
              {d.name}（{d.termCount} 語）
            </option>
          ))}
        </select>
      </label>
      <form
        className={styles.add}
        onSubmit={(event) => {
          event.preventDefault();
          void run({
            type: "AddDictionaryTerm",
            dictionaryId: dictionary.id,
            term: term.trim(),
            alias: alias.trim() || null,
          }).then((result) => {
            if (result.status === "rejected") return setError(result.message);
            setError(null);
            setTerm("");
            setAlias("");
            termRef.current?.focus();
            // すでにある語に誤りだけを足すと、語の数は変わらない。
            void run({ type: "RequestDictionaryTerms", dictionaryId: dictionary.id });
          });
        }}
      >
        <label className={styles.field}>
          <span>正しい書き方</span>
          <input ref={termRef} value={term} maxLength={64} onChange={(e) => setTerm(e.target.value)} />
        </label>
        <label className={styles.field}>
          <span>よくある聞き取りの誤り（任意）</span>
          <input value={alias} maxLength={64} onChange={(e) => setAlias(e.target.value)} />
        </label>
        {error && (
          <p className={styles.error} role="alert">
            {error}
          </p>
        )}
        <Button type="submit" variant="primary" disabled={!term.trim()}>
          辞書に追加
        </Button>
      </form>
      <input
        className={styles.search}
        type="search"
        value={query}
        placeholder="登録した語を絞り込む"
        aria-label="登録した語を絞り込む"
        onChange={(e) => setQuery(e.target.value)}
      />
      <ul className={styles.terms} aria-label="登録した語">
        {found.slice(0, SHOWN_TERMS).map((t) => (
          <li key={t.term}>
            <span>{t.term}</span>
            {(t.reading || t.aliases.length > 0) && (
              <span className={styles.note}>
                {[t.reading, t.aliases.length > 0 ? `誤り: ${t.aliases.join("、")}` : null]
                  .filter(Boolean)
                  .join(" · ")}
              </span>
            )}
          </li>
        ))}
        {terms === null && <li className={styles.note}>読み込み中…</li>}
        {terms !== null && found.length === 0 && (
          <li className={styles.note}>{terms.length === 0 ? "まだ語がありません。" : "当てはまる語はありません。"}</li>
        )}
        {found.length > SHOWN_TERMS && (
          <li className={styles.note}>ほか {found.length - SHOWN_TERMS} 語。絞り込むと出ます。</li>
        )}
      </ul>
      <Button onClick={onOpenLibrary}>辞書の画面を開く</Button>
    </>
  );
}
