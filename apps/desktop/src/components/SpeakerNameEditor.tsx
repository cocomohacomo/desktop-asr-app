import type { SpeakerView } from "@desktop-asr/contract";
import { useEffect, useRef, useState } from "react";
import { speakerCandidates } from "../app/speakerRename.ts";
import styles from "./SpeakerNameEditor.module.css";

export interface SpeakerNameEditorProps {
  initial: string;
  speakers: readonly SpeakerView[];
  colors: ReadonlyMap<string, number>;
  /** 欄が開くまでに打たれた文字を受け取る（無ければ空）。 */
  takeTyped?: () => string;
  onCommit: (name: string) => void;
  /** 取り消し。escaped は Esc で閉じたとき true（外へ出ただけなら false）。 */
  onCancel: (escaped: boolean) => void;
}

/**
 * 段落頭の名前欄（v3.0 §3.2）。打つと話者の候補を出す。
 * ↑↓ で候補、Enter で確定（候補を選んでいればその話者）、Tab は候補を補って確定、Esc・外へ出たら取り消し。
 */
export function SpeakerNameEditor({
  initial,
  speakers,
  colors,
  takeTyped,
  onCommit,
  onCancel,
}: SpeakerNameEditorProps) {
  const [value, setValue] = useState(initial);
  const [active, setActive] = useState(-1);
  const inputRef = useRef<HTMLInputElement>(null);
  const done = useRef(false);
  const candidates = speakerCandidates(speakers, value === initial ? "" : value);

  /** 開くまでに打たれた文字を入れた（選び直すと、続きの入力で消える）。 */
  const started = useRef(false);

  useEffect(() => {
    if (started.current) return;
    const typed = takeTyped?.() ?? "";
    inputRef.current?.focus({ preventScroll: true });
    inputRef.current?.select();
    if (typed === "") return;
    started.current = true;
    // 打ったのと同じに入れる（描き直しを待つと、続きの入力と順番が前後する）。
    window.document.execCommand("insertText", false, typed);
    // 開いたときに 1 度だけ。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const commit = (name: string) => {
    if (done.current) return;
    done.current = true;
    onCommit(name);
  };
  const cancel = (escaped: boolean) => {
    if (done.current) return;
    done.current = true;
    onCancel(escaped);
  };

  return (
    <span className={styles.editor} data-nontext="" data-shortcut-context="name">
      <input
        ref={inputRef}
        className={styles.input}
        value={value}
        aria-label="話者名（Enter で確定、Esc で取り消し）"
        aria-autocomplete="list"
        style={{ width: `${Math.max(4, [...value].length + 1.5)}em` }}
        onChange={(event) => {
          setValue(event.target.value);
          setActive(-1);
        }}
        onBlur={() => cancel(false)}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          const key = event.key;
          if (key === "ArrowDown" || key === "ArrowUp") {
            event.preventDefault();
            event.stopPropagation();
            const n = candidates.length;
            if (n === 0) return;
            setActive((i) =>
              key === "ArrowDown" ? (i + 1) % n : i <= 0 ? n - 1 : i - 1,
            );
            return;
          }
          if (key === "Enter" || key === "Tab") {
            event.preventDefault();
            event.stopPropagation();
            const picked =
              active >= 0
                ? candidates[active]
                : key === "Tab" && candidates.length === 1 && value !== initial
                  ? candidates[0]
                  : undefined;
            commit(picked?.name ?? value);
            return;
          }
          if (key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            cancel(true);
          }
        }}
      />
      <span className={styles.sep} aria-hidden="true">
        {" : "}
      </span>
      {candidates.length > 0 && (
        <span className={styles.list} role="listbox" aria-label="話者の候補">
          {candidates.map((speaker, index) => (
            <span
              key={speaker.id}
              role="option"
              aria-selected={index === active}
              className={styles.option}
              data-active={index === active}
              onMouseDown={(event) => {
                event.preventDefault();
                commit(speaker.name);
              }}
            >
              <span
                className={styles.swatch}
                style={{ background: `var(--speaker-${colors.get(speaker.id) ?? "none"})` }}
                aria-hidden="true"
              />
              {speaker.name}
            </span>
          ))}
          <span className={styles.hint}>
            Enter で確定 · 新しい名前も可 · 空欄で未割当 · Esc で取消
          </span>
        </span>
      )}
    </span>
  );
}
