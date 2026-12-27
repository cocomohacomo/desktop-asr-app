import type {
  Command,
  CommandResult,
  DictionaryTerm,
  DictionaryView,
} from "@desktop-asr/contract";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { DialogWindow as DictionaryWindow } from "./DialogWindow.tsx";
import { dictionaryNameProblem } from "../app/dictionaryLibrary.ts";
import {
  allCategories,
  csvBytes,
  csvFileName,
  decodeCsvBytes,
  parseCsvTerms,
} from "../app/dictionaryCsv.ts";
import { DictionaryBulkGrid, TermGrid } from "./DictionaryBulkGrid.tsx";
import { blankRow, rowProblems, termsFromRows, type GridRow } from "../app/dictionaryGrid.ts";
import { Button } from "./Button.tsx";
import { DictionaryTermList } from "./DictionaryTermList.tsx";
import styles from "./DictionaryDialogs.module.css";

/** 作成と同時に取り込む CSV。 */
export type CsvToImport = { kind: "path"; path: string } | { kind: "text"; text: string };

export interface DictionaryCreateDialogProps {
  dictionaries: readonly DictionaryView[];
  onCancel: () => void;
  /** 作成する（用語は空でもよい）。`csv` があれば作った辞書へ取り込む。 */
  onCreate: (name: string, terms: DictionaryTerm[], csv: CsvToImport | null) => void;
  /** OS からのファイルのドロップ（本番）。 */
  onFileDrop?: (handler: (paths: string[]) => void) => () => void;
}

const CSV_ACCEPT = ".csv,.tsv,.txt,text/csv";

/** 一覧の 1 行の「書き出し」「取り込み」（辞書 1 つを CSV で出し入れする）。 */
export function DictionaryCsvActions({
  dictionary,
  onExport,
  onCommand,
}: {
  dictionary: DictionaryView;
  onExport: () => void;
  onCommand: (command: Command) => Promise<CommandResult>;
}) {
  const input = useRef<HTMLInputElement>(null);
  /** 選んだ CSV（足すか置き換えるかを尋ねている）。 */
  const [picked, setPicked] = useState<{ name: string; text: string } | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const pick = async (file: File) => {
    setProblem(null);
    try {
      setPicked({
        name: file.name,
        text: decodeCsvBytes(new Uint8Array(await file.arrayBuffer())),
      });
    } catch (error) {
      setProblem((error as Error).message);
    }
  };
  const importAs = async (replace: boolean) => {
    if (!picked) return;
    setPicked(null);
    const result = await onCommand({
      type: "ImportDictionaryCsv",
      dictionaryId: dictionary.id,
      source: { kind: "text", text: picked.text },
      replace,
    });
    setProblem(result.status === "rejected" ? result.message : null);
  };
  if (picked) {
    return (
      <div className={styles.row} role="group" aria-label={`${dictionary.name}への取り込み`}>
        <span className={styles.hint}>「{picked.name}」を取り込みます。</span>
        <Button
          variant="primary"
          autoFocus
          title="同じ用語は置き換え、無い語を足します"
          onClick={() => void importAs(false)}
        >
          今の語に足す
        </Button>
        {dictionary.termCount > 0 && (
          <Button onClick={() => void importAs(true)}>
            今の {dictionary.termCount} 語を置き換える
          </Button>
        )}
        <Button onClick={() => setPicked(null)}>やめる</Button>
      </div>
    );
  }
  return (
    <>
      {problem && (
        <span className={styles.problem} role="alert">
          {problem}
        </span>
      )}
      <input
        ref={input}
        type="file"
        accept={CSV_ACCEPT}
        hidden
        aria-label={`${dictionary.name}に取り込む CSV`}
        onChange={(event) => {
          const file = event.target.files?.[0];
          event.target.value = "";
          if (file) void pick(file);
        }}
      />
      <Button
        disabled={dictionary.termCount === 0}
        aria-label={`${dictionary.name}を CSV に書き出す`}
        onClick={onExport}
      >
        書き出し
      </Button>
      <Button aria-label={`${dictionary.name}に CSV を取り込む`} onClick={() => input.current?.click()}>
        取り込み
      </Button>
    </>
  );
}

/** CSV を選ぶ・ドロップする欄（作成・編集で共通）。読めたら `onSource` に渡す。 */
function CsvPicker({
  onFile,
  onFileDrop,
  children,
}: {
  onFile: (file: File) => void;
  onFileDrop?: (handler: (paths: string[]) => void) => () => void;
  children: (open: () => void) => ReactNode;
}) {
  const [dragging, setDragging] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  return (
    <section
      className={[styles.csv, dragging ? styles.dragging : ""].filter(Boolean).join(" ")}
      aria-label="CSV"
      data-native-drop={onFileDrop ? "" : undefined}
      onDragOver={(event) => {
        if (!event.dataTransfer.types.includes("Files")) return;
        event.preventDefault();
        setDragging(true);
      }}
      onDragLeave={() => setDragging(false)}
      onDrop={(event) => {
        event.preventDefault();
        setDragging(false);
        const file = event.dataTransfer.files[0];
        if (file) onFile(file);
      }}
    >
      <input
        ref={input}
        type="file"
        accept={CSV_ACCEPT}
        hidden
        onChange={(event) => {
          const file = event.target.files?.[0];
          event.target.value = "";
          if (file) onFile(file);
        }}
      />
      {children(() => input.current?.click())}
    </section>
  );
}

const CSV_HINT =
  "見出し（用語・読み・表示ゆらぎ・カテゴリ・重み）があれば列の名前で読みます。表示ゆらぎは「、」区切りか、「表示ゆらぎ1」「表示ゆらぎ2」…と列を分けて複数書けます。文字コードは UTF-8（Excel なら「CSV UTF-8」）。";

/** 辞書を作成するウィンドウ: 名前と、最初の用語（任意、まとめ入力）。 */
export function DictionaryCreateDialog({
  dictionaries,
  onCancel,
  onCreate,
  onFileDrop,
}: DictionaryCreateDialogProps) {
  const [name, setName] = useState("");
  const [rows, setRows] = useState<GridRow[]>(() => [blankRow()]);
  const [touched, setTouched] = useState(false);
  /** 取り込む CSV（表示名・語数の目安と一緒に持つ）。 */
  const [csv, setCsv] = useState<{ source: CsvToImport; label: string } | null>(null);
  const [csvProblem, setCsvProblem] = useState<string | null>(null);
  const problem = dictionaryNameProblem(name, dictionaries);
  const terms = termsFromRows(rows, []);
  const rowIssues = rowProblems(rows);
  const baseName = (path: string) => path.split(/[\\/]/).pop() ?? path;
  const nameFrom = (file: string) => {
    // 辞書名が空なら、ファイル名（拡張子なし）を入れておく。
    if (!name.trim()) setName(file.replace(/\.[^.]+$/, ""));
  };
  const pickFile = async (file: File) => {
    try {
      const text = decodeCsvBytes(new Uint8Array(await file.arrayBuffer()));
      // 語数の目安（取り込みの規則はコアが確かめる）。
      let count = "";
      try {
        count = `・${parseCsvTerms(text).length} 語`;
      } catch (error) {
        setCsvProblem((error as Error).message);
        return;
      }
      setCsvProblem(null);
      setCsv({ source: { kind: "text", text }, label: `${file.name}${count}` });
      nameFrom(file.name);
    } catch (error) {
      setCsvProblem((error as Error).message);
    }
  };
  const nameRef = useRef(name);
  nameRef.current = name;
  useEffect(() => {
    if (!onFileDrop) return undefined;
    return onFileDrop((paths) => {
      const path = paths.find((p) => /\.(csv|tsv|txt)$/i.test(p));
      if (!path) {
        setCsvProblem("CSV（.csv）のファイルをドロップしてください。");
        return;
      }
      setCsvProblem(null);
      setCsv({ source: { kind: "path", path }, label: baseName(path) });
      if (!nameRef.current.trim()) setName(baseName(path).replace(/\.[^.]+$/, ""));
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [onFileDrop]);
  const submit = () => {
    setTouched(true);
    if (problem || rowIssues.size > 0) return;
    onCreate(name.trim(), terms, csv?.source ?? null);
  };
  return (
    <DictionaryWindow
      title="辞書を作成"
      wide
      onClose={onCancel}
      footer={
        <>
          <Button onClick={onCancel}>取消</Button>
          <Button
            variant="primary"
            disabled={(touched && problem !== null) || rowIssues.size > 0}
            title={rowIssues.size > 0 ? "最初の用語に直す行があります" : undefined}
            onClick={submit}
          >
            作成{terms.length > 0 ? `（${terms.length} 語）` : ""}
            {csv ? "・CSV を取り込む" : ""}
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
      <div className={styles.field}>
        <span className={styles.label}>
          最初の用語 <span className={styles.optional}>（任意・あとで追加できます）</span>
        </span>
        <TermGrid
          rows={rows}
          onRowsChange={setRows}
          categories={allCategories([], terms)}
          maxHeight={220}
          label="最初の用語"
        />
      </div>
      <CsvPicker onFile={(file) => void pickFile(file)} onFileDrop={onFileDrop}>
        {(open) => (
          <>
            <span className={styles.label}>
              CSV から登録 <span className={styles.optional}>（任意・ドロップかファイルを開く）</span>
            </span>
            <p className={styles.hint}>{CSV_HINT}</p>
            <div className={styles.row}>
              <span className={styles.static}>{csv ? csv.label : "CSV は選んでいません"}</span>
              <span className={styles.spacer} />
              {csv && <Button onClick={() => setCsv(null)}>外す</Button>}
              <Button onClick={open}>CSV を開く…</Button>
            </div>
            {csvProblem && (
              <span className={styles.problem} role="alert">
                {csvProblem}
              </span>
            )}
          </>
        )}
      </CsvPicker>
    </DictionaryWindow>
  );
}

export interface DictionaryEditDialogProps {
  dictionary: DictionaryView;
  dictionaries: readonly DictionaryView[];
  terms: DictionaryTerm[];
  /** 登録したカテゴリ（語が無くても残す分類）。 */
  categories?: readonly string[];
  onCommand: (command: Command) => Promise<CommandResult>;
  onClose: () => void;
  /** CSV を書き出す（保存先を選んで書く。ブラウザではダウンロード）。 */
  onExportCsv?: (fileName: string, data: Uint8Array) => Promise<void>;
  /** OS からのファイルのドロップ（本番）。無ければ画面のドロップで本文を読む。 */
  onFileDrop?: (handler: (paths: string[]) => void) => () => void;
}

/** 辞書を編集するウィンドウ: 名前、用語の一覧（追加・編集・削除・カテゴリ・移動）、まとめて編集、CSV、辞書の削除。 */
export function DictionaryEditDialog({
  dictionary,
  dictionaries,
  terms,
  categories = [],
  onCommand,
  onClose,
  onExportCsv,
  onFileDrop,
}: DictionaryEditDialogProps) {
  const [name, setName] = useState(dictionary.name);
  const [bulkOpen, setBulkOpen] = useState(false);
  const [csvReplace, setCsvReplace] = useState(false);
  const [csvProblem, setCsvProblem] = useState<string | null>(null);
  const csvReplaceRef = useRef(csvReplace);
  csvReplaceRef.current = csvReplace;
  const commandRef = useRef(onCommand);
  commandRef.current = onCommand;
  const importCsv = async (source: { kind: "path"; path: string } | { kind: "text"; text: string }) => {
    const result = await commandRef.current({
      type: "ImportDictionaryCsv",
      dictionaryId: dictionary.id,
      source,
      replace: csvReplaceRef.current,
    });
    setCsvProblem(result.status === "rejected" ? result.message : null);
  };
  const importFile = async (file: File) => {
    try {
      const text = decodeCsvBytes(new Uint8Array(await file.arrayBuffer()));
      await importCsv({ kind: "text", text });
    } catch (error) {
      setCsvProblem((error as Error).message);
    }
  };
  // 本番は OS のドロップでパスが届く（画面のドロップではファイルの中身を受け取れない）。
  useEffect(() => {
    if (!onFileDrop) return undefined;
    return onFileDrop((paths) => {
      const path = paths.find((p) => /\.(csv|tsv|txt)$/i.test(p));
      if (path) void importCsv({ kind: "path", path });
      else setCsvProblem("CSV（.csv）のファイルをドロップしてください。");
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [onFileDrop, dictionary.id]);
  const others = dictionaries.filter((d) => d.id !== dictionary.id);

  const [confirmDelete, setConfirmDelete] = useState(false);
  const problem = dictionary.common ? null : dictionaryNameProblem(name, dictionaries, dictionary.id);
  const rename = () => {
    if (dictionary.common || problem || name.trim() === dictionary.name) return;
    void onCommand({ type: "RenameDictionary", dictionaryId: dictionary.id, name: name.trim() });
  };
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
          categories={categories}
          otherDictionaries={others}
          onCommand={onCommand}
        />
      </div>
      <section className={styles.bulk} aria-label="まとめて編集">
        {bulkOpen ? (
          <>
            <span className={styles.label}>まとめて編集</span>
            <DictionaryBulkGrid
              key={dictionary.id}
              terms={terms}
              categories={allCategories(categories, terms)}
              onSave={async (next) => {
                const result = await onCommand({
                  type: "SetDictionaryTerms",
                  dictionaryId: dictionary.id,
                  terms: next,
                });
                return result.status === "rejected" ? result.message : null;
              }}
              onClose={() => setBulkOpen(false)}
            />
          </>
        ) : (
          <div className={styles.row}>
            <Button onClick={() => setBulkOpen(true)}>まとめて編集…</Button>
            <span className={styles.hint}>
              見出し付きの表で全部の語を一度に直します（Excel からの貼り付け可）。
            </span>
          </div>
        )}
      </section>
      <CsvPicker onFile={(file) => void importFile(file)} onFileDrop={onFileDrop}>
        {(open) => (
          <>
            <span className={styles.label}>CSV</span>
            <p className={styles.hint}>ここへ CSV をドロップするか、「CSV を開く」で選びます。{CSV_HINT}</p>
            <div className={styles.row}>
              <label className={styles.radio}>
                <input
                  type="radio"
                  name="csv-mode"
                  checked={!csvReplace}
                  onChange={() => setCsvReplace(false)}
                />
                追加（同じ用語は置き換え）
              </label>
              <label className={styles.radio}>
                <input
                  type="radio"
                  name="csv-mode"
                  checked={csvReplace}
                  onChange={() => setCsvReplace(true)}
                />
                すべて置き換え
              </label>
              <span className={styles.spacer} />
              <Button onClick={open}>CSV を開く…</Button>
              <Button
                disabled={!onExportCsv || terms.length === 0}
                onClick={() => void onExportCsv?.(csvFileName(dictionary.name), csvBytes(terms))}
              >
                CSV に書き出す…
              </Button>
            </div>
            {csvProblem && (
              <span className={styles.problem} role="alert">
                {csvProblem}
              </span>
            )}
          </>
        )}
      </CsvPicker>
    </DictionaryWindow>
  );
}
