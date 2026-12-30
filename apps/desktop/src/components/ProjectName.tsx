import { t } from "../locales/index.ts";
import type { CommandResult } from "@desktop-asr/contract";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import styles from "./QuickMenu.module.css";

const EXTENSION = /\.vdoc$/i;

export interface ProjectNameProps {
  /** ファイル名（まだ保存していなければ、付けた名前か取り込んだ音声の名前）。 */
  name: string;
  /** まだ保存していない（音声の拡張子は、文書の名前には使わない）。 */
  unsaved: boolean;
  /** 押せるときの説明。 */
  hint: string;
  /** 増えるたびに欄を開く。 */
  request: number;
  onRename: (name: string) => Promise<CommandResult>;
  /** 名前の欄を閉じた（本文へ戻る）。 */
  onDone: () => void;
}

/** クイックメニューの文書名。押すとその場で入力欄になり、Enter か外を押すとファイル名を変える。Esc でやめる。 */
export function ProjectName({ name, unsaved, hint, request, onRename, onDone }: ProjectNameProps) {
  const stem = unsaved ? name.replace(/\.[^.]+$/, "") : name.replace(EXTENSION, "");
  const [draft, setDraft] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const busy = useRef(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const opened = useRef(request);
  useEffect(() => {
    if (opened.current === request) return;
    opened.current = request;
    setDraft((now) => now ?? stem);
  }, [request, stem]);

  const close = (toText: boolean) => {
    setDraft(null);
    setProblem(null);
    if (toText) onDone();
  };
  const commit = async (value: string, byKey: boolean) => {
    if (busy.current) return;
    const next = value.trim();
    if (next === "" || next === stem) return close(byKey);
    busy.current = true;
    const result = await onRename(next).finally(() => {
      busy.current = false;
    });
    // 断られたら、直せるように欄を残して理由を出す。
    if (result.status === "rejected") setProblem(result.message);
    else close(byKey);
  };

  if (draft === null) {
    return (
      <button
        type="button"
        className={styles.projectButton}
        title={hint}
        onClick={() => setDraft(stem)}
      >
        {name}
      </button>
    );
  }
  return (
    <span className={styles.rename} data-shortcut-context="name">
      <input
        ref={inputRef}
        className={styles.renameInput}
        value={draft}
        // 名前の長さに合わせる（全角は 2 文字分）。
        size={Math.min(40, Math.max(12, [...draft].reduce((n, c) => n + (c > "\xff" ? 2 : 1), 1)))}
        aria-label={t("projectName.ariaLabel")}
        aria-invalid={problem !== null}
        aria-describedby={problem ? "rename-problem" : undefined}
        autoFocus
        spellCheck={false}
        onFocus={(e) => e.currentTarget.select()}
        onChange={(e) => {
          setDraft(e.target.value);
          setProblem(null);
        }}
        onKeyDown={(e) => {
          // 日本語入力の変換中の Enter・Esc は、変換の確定・取り消し。
          if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return;
          if (e.key === "Enter") void commit(e.currentTarget.value, true);
          else if (e.key === "Escape") close(true);
          else return;
          e.preventDefault();
          e.stopPropagation();
        }}
        onBlur={(e) => {
          if (problem) close(false);
          else void commit(e.currentTarget.value, false);
        }}
      />
      <span className={styles.extension}>.vdoc</span>
      {/* 欄のある段は、はみ出した分を隠すので、外に出して置く。 */}
      {problem &&
        createPortal(
          <span
            id="rename-problem"
            className={styles.renameProblem}
            style={{ left: inputRef.current?.getBoundingClientRect().left }}
            role="alert"
          >
            {problem}
          </span>,
          window.document.body,
        )}
    </span>
  );
}
