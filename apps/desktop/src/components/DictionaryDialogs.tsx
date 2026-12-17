import type {
  Command,
  CommandResult,
  DictionaryTerm,
  DictionaryView,
} from "@desktop-asr/contract";
import { X } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { dictionaryNameProblem, parseTermLines } from "../app/dictionaryLibrary.ts";
import { Button } from "./Button.tsx";
import { DictionaryTermList } from "./DictionaryTermList.tsx";
import { IconButton } from "./IconButton.tsx";
import styles from "./DictionaryDialogs.module.css";

/** 辞書ライブラリのウィンドウの枠（Esc・外側のクリックで閉じる）。 */
function DictionaryWindow({
  title,
  wide = false,
  onClose,
  children,
  footer,
}: {
  title: string;
  wide?: boolean;
  onClose: () => void;
  children: ReactNode;
  footer: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useEffect(() => {
    const root = ref.current;
    (root?.querySelector<HTMLElement>("[data-autofocus]") ?? root)?.focus();
    // フォーカスがどこにあっても Esc で閉じる（入力中の変換は除く）。
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing || event.defaultPrevented) return;
      event.preventDefault();
      closeRef.current();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  return (
    <div
      className={styles.backdrop}
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        ref={ref}
        className={[styles.window, wide ? styles.wide : ""].filter(Boolean).join(" ")}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        tabIndex={-1}
      >
        <header className={styles.head}>
          <h2 className={styles.title}>{title}</h2>
          <IconButton icon={X} label="閉じる（Esc）" onClick={onClose} />
        </header>
        <div className={styles.body}>{children}</div>
        <footer className={styles.foot}>{footer}</footer>
      </div>
    </div>
  );
}

export interface DictionaryCreateDialogProps {
  dictionaries: readonly DictionaryView[];
  onCancel: () => void;
  /** 作成する（用語は空でもよい）。 */
  onCreate: (name: string, terms: DictionaryTerm[]) => void;
}

/** 辞書を作成するウィンドウ: 名前と、最初の用語（任意、まとめ入力）。 */
export function DictionaryCreateDialog({
  dictionaries,
  onCancel,
  onCreate,
}: DictionaryCreateDialogProps) {
  const [name, setName] = useState("");
  const [lines, setLines] = useState("");
  const [touched, setTouched] = useState(false);
  const problem = dictionaryNameProblem(name, dictionaries);
  const terms = parseTermLines(lines);
  const submit = () => {
    setTouched(true);
    if (!problem) onCreate(name.trim(), terms);
  };
  return (
    <DictionaryWindow
      title="辞書を作成"
      onClose={onCancel}
      footer={
        <>
          <Button onClick={onCancel}>取消</Button>
          <Button variant="primary" disabled={touched && problem !== null} onClick={submit}>
            作成{terms.length > 0 ? `（${terms.length} 語）` : ""}
          </Button>
        </>
      }
    >
      <label className={styles.field}>
        <span className={styles.label}>辞書名</span>
        <input
          data-autofocus
          className={styles.input}
          value={name}
          placeholder="例: 医療用語、社内の製品名"
          onChange={(event) => setName(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.nativeEvent.isComposing) {
              event.preventDefault();
              submit();
            }
          }}
        />
        {touched && problem && <span className={styles.problem}>{problem}</span>}
      </label>
      <label className={styles.field}>
        <span className={styles.label}>
          最初の用語 <span className={styles.optional}>（任意・あとで追加できます）</span>
        </span>
        <textarea
          className={styles.textarea}
          rows={6}
          value={lines}
          placeholder={"1 行に 1 語。読みがあればタブで続ける\n例: 音声認識\tおんせいにんしき"}
          onChange={(event) => setLines(event.target.value)}
        />
      </label>
    </DictionaryWindow>
  );
}

export interface DictionaryEditDialogProps {
  dictionary: DictionaryView;
  dictionaries: readonly DictionaryView[];
  terms: DictionaryTerm[];
  onCommand: (command: Command) => Promise<CommandResult>;
  onClose: () => void;
}

/** 辞書を編集するウィンドウ: 名前、用語の一覧（追加・編集・削除）、まとめて置き換え、辞書の削除。 */
export function DictionaryEditDialog({
  dictionary,
  dictionaries,
  terms,
  onCommand,
  onClose,
}: DictionaryEditDialogProps) {
  const [name, setName] = useState(dictionary.name);
  const [bulk, setBulk] = useState("");
  const [confirmDelete, setConfirmDelete] = useState(false);
  const problem = dictionary.common ? null : dictionaryNameProblem(name, dictionaries, dictionary.id);
  const rename = () => {
    if (dictionary.common || problem || name.trim() === dictionary.name) return;
    void onCommand({ type: "RenameDictionary", dictionaryId: dictionary.id, name: name.trim() });
  };
  const replacement = parseTermLines(bulk);
  return (
    <DictionaryWindow
      title={`辞書を編集: ${dictionary.name}`}
      wide
      onClose={onClose}
      footer={
        <>
          {!dictionary.common &&
            (confirmDelete ? (
              <span className={styles.danger}>
                「{dictionary.name}」を削除します（{dictionary.termCount} 語）。
                <Button onClick={() => setConfirmDelete(false)}>やめる</Button>
                <Button
                  onClick={() =>
                    void onCommand({ type: "DeleteDictionary", dictionaryId: dictionary.id }).then(
                      (result) => {
                        if (result.status !== "rejected") onClose();
                      },
                    )
                  }
                >
                  削除する
                </Button>
              </span>
            ) : (
              <Button onClick={() => setConfirmDelete(true)}>辞書を削除…</Button>
            ))}
          <span className={styles.spacer} />
          <Button variant="primary" onClick={onClose}>
            閉じる
          </Button>
        </>
      }
    >
      <label className={styles.field}>
        <span className={styles.label}>辞書名</span>
        {dictionary.common ? (
          <span className={styles.static}>
            {dictionary.name}（共通辞書。名前は変えられません）
          </span>
        ) : (
          <input
            className={styles.input}
            value={name}
            onChange={(event) => setName(event.target.value)}
            onBlur={rename}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !event.nativeEvent.isComposing) {
                event.preventDefault();
                rename();
              }
            }}
          />
        )}
        {problem && <span className={styles.problem}>{problem}</span>}
      </label>
      <div className={styles.field}>
        <span className={styles.label}>用語（{terms.length} 語）</span>
        <DictionaryTermList
          key={dictionary.id}
          dictionaryId={dictionary.id}
          terms={terms}
          onCommand={onCommand}
        />
      </div>
      <details className={styles.bulk}>
        <summary>まとめて置き換え</summary>
        <textarea
          className={styles.textarea}
          rows={5}
          value={bulk}
          placeholder="1 行に 1 語。読みがあればタブで続ける（いまの用語はすべて置き換わります）"
          onChange={(event) => setBulk(event.target.value)}
        />
        <Button
          disabled={replacement.length === 0}
          onClick={() =>
            void onCommand({
              type: "SetDictionaryTerms",
              dictionaryId: dictionary.id,
              terms: replacement,
            }).then(() => setBulk(""))
          }
        >
          {replacement.length} 語で置き換え
        </Button>
      </details>
    </DictionaryWindow>
  );
}
