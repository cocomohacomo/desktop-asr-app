import type { SpeakerView } from "@desktop-asr/contract";
import { useEffect, useRef, useState } from "react";
import { isTab } from "../app/keyboardShortcuts.ts";
import { halfWidthDigits, newSpeakerName, speakerCandidates } from "../app/speakerRename.ts";
import styles from "./SpeakerNameEditor.module.css";
import { tr } from "../i18n.ts";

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
 * 段落頭の話者の選択（v3.0 §3.2）。候補・新しい話者・未割当の一覧をいつも出し、打って絞り込む・名付ける。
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
  /** 欄を押すまで、画面のキーボードは出さない（一覧から選ぶだけなら要らない）。 */
  const [typing, setTyping] = useState(false);
  const typed = value === initial ? "" : value.trim();
  const candidates = speakerCandidates(speakers, typed);
  const created = halfWidthDigits(typed) || newSpeakerName(speakers);
  const known = speakers.some((s) => halfWidthDigits(s.name.trim()) === created);
  const options: { key: string; label: string; name: string; color: number | null }[] = [
    ...candidates.map((s) => ({
      key: s.id,
      label: s.name,
      name: s.name,
      color: colors.get(s.id) ?? null,
    })),
    ...(known
      ? []
      : [{ key: "new", label: tr("speakerNameEditor.newLabel", { created }), name: created, color: null }]),
    ...(typed === "" && initial !== ""
      ? [{ key: "none", label: tr("speakerNameEditor.noneLabel"), name: "", color: null }]
      : []),
  ];

  /** 開くまでに打たれた文字を入れた（選び直すと、続きの入力で消える）。 */
  const started = useRef(false);

  useEffect(() => {
    if (started.current) return;
    const early = takeTyped?.() ?? "";
    inputRef.current?.focus({ preventScroll: true });
    inputRef.current?.select();
    if (early === "") return;
    started.current = true;
    // 打ったのと同じに入れる（描き直しを待つと、続きの入力と順番が前後する）。
    window.document.execCommand("insertText", false, early);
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
        inputMode={typing ? "text" : "none"}
        onPointerDown={() => setTyping(true)}
        aria-label={tr("speakerNameEditor.label")}
        aria-autocomplete="list"
        style={{ width: `${Math.max(4, [...value].length + 1.5)}em` }}
        onChange={(event) => {
          setValue(event.target.value);
          setActive(-1);
        }}
        onBlur={() => cancel(false)}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          const key = isTab(event.nativeEvent) ? "Tab" : event.key;
          if (key === "ArrowDown" || key === "ArrowUp") {
            event.preventDefault();
            event.stopPropagation();
            const n = options.length;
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
                ? options[active]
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
      <span className={styles.list} role="listbox" aria-label={tr("speakerNameEditor.label2")}>
        {options.map((option, index) => (
          <span
            key={option.key}
            role="option"
            aria-selected={index === active}
            className={styles.option}
            data-active={index === active}
            onMouseDown={(event) => {
              event.preventDefault();
              commit(option.name);
            }}
          >
            <span
              className={styles.swatch}
              style={{ background: `var(--speaker-${option.color ?? "none"})` }}
              aria-hidden="true"
            />
            {option.label}
          </span>
        ))}
        <span className={styles.hint}>
          {tr("speakerNameEditor.text")}
        </span>
      </span>
    </span>
  );
}
