import { X } from "lucide-react";
import { useState } from "react";
import styles from "./AliasInput.module.css";
import { tr } from "../i18n.ts";

export interface AliasInputProps {
  value: readonly string[];
  onChange: (next: string[]) => void;
  /** 用語（同じ表記は表示ゆらぎにできない）。 */
  term?: string;
  label?: string;
  /** 空のときの案内（既定は表示ゆらぎ用）。 */
  placeholder?: string;
}

/** 区切りの文字（打つと 1 つの表示ゆらぎとして確定する）。 */
const SEPARATORS = /[、,，|]/;

/**
 * 表示ゆらぎ（別名）を複数入れる欄。Enter か「、」で 1 つずつ確定し、× で外す。
 * 空の欄で Backspace を押すと最後の 1 つを入力欄へ戻す。
 */
export function AliasInput({
  value,
  onChange,
  term,
  label = tr("common.aliases"),
  placeholder = tr("aliasInput.placeholder"),
}: AliasInputProps) {
  const [text, setText] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const commit = (raw: string) => {
    const parts = raw.split(SEPARATORS).map((p) => p.trim()).filter(Boolean);
    if (parts.length === 0) return;
    const next = [...value];
    for (const part of parts) {
      if (part === term?.trim()) {
        setProblem(tr("aliasInput.commitSetProblem", { part }));
        continue;
      }
      if (!next.includes(part)) next.push(part);
    }
    onChange(next);
    setText("");
  };
  return (
    <div className={styles.root}>
      <div className={styles.box}>
        {value.map((alias) => (
          <span key={alias} className={styles.chip}>
            {alias}
            <button
              type="button"
              className={styles.remove}
              aria-label={tr("aliasInput.buttonLabel", { label, alias })}
              onClick={() => onChange(value.filter((a) => a !== alias))}
            >
              <X size={12} aria-hidden="true" />
            </button>
          </span>
        ))}
        <input
          className={styles.input}
          aria-label={label}
          placeholder={value.length === 0 ? placeholder : tr("aliasInput.placeholder2")}
          value={text}
          onChange={(e) => {
            setProblem(null);
            const next = e.target.value;
            if (SEPARATORS.test(next)) commit(next);
            else setText(next);
          }}
          onBlur={() => commit(text)}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing) return;
            if (e.key === "Enter" && text.trim()) {
              // 確定だけにする（フォームの保存はしない）。
              e.preventDefault();
              commit(text);
            } else if (e.key === "Backspace" && !text && value.length > 0) {
              e.preventDefault();
              setText(value.at(-1) ?? "");
              onChange(value.slice(0, -1));
            }
          }}
        />
      </div>
      {problem && <span className={styles.problem}>{problem}</span>}
    </div>
  );
}
