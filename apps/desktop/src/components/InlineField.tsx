import { useEffect, useRef, useState } from "react";
import styles from "./PersonRow.module.css";

/**
 * 一覧の中で、その場で直す欄。Enter か、ほかへ移ったときに反映し、Esc で元に戻す（保存のボタンは無い）。
 * 反映できなかったときは元の値へ戻す（理由は `onCommit` の側で出す）。
 */
export function InlineField({
  value,
  label,
  placeholder,
  title,
  disabled = false,
  required = false,
  maxLength,
  framed = false,
  onCommit,
}: {
  value: string;
  label: string;
  placeholder?: string;
  title?: string;
  disabled?: boolean;
  /** 空にできない（空のまま離れると元に戻す）。 */
  required?: boolean;
  maxLength?: number;
  /** いつも枠を出す。 */
  framed?: boolean;
  onCommit: (next: string) => Promise<boolean>;
}) {
  const [text, setText] = useState(value);
  const typed = useRef(value);
  /** 送って、まだ一覧に届いていない値（同じものを 2 回送らない）。 */
  const sent = useRef<string | null>(null);
  const change = (next: string) => {
    typed.current = next;
    setText(next);
  };
  useEffect(() => {
    sent.current = null;
    change(value);
  }, [value]);
  const commit = () => {
    const next = typed.current.trim();
    if (next === (sent.current ?? value)) return;
    if (required && !next) return change(sent.current ?? value);
    sent.current = next;
    void onCommit(next).then((ok) => {
      if (ok || sent.current !== next) return;
      sent.current = null;
      if (typed.current.trim() === next) change(value);
    });
  };
  const latest = useRef(commit);
  latest.current = commit;
  // 本文を押すとパネルごと消え、欄から離れた知らせが来ない。消えるときにも反映する。
  useEffect(() => () => latest.current(), []);
  return (
    <input
      className={`${styles.field} ${framed ? styles.framed : ""}`}
      value={text}
      aria-label={label}
      placeholder={placeholder}
      title={title}
      disabled={disabled}
      maxLength={maxLength}
      onChange={(event) => change(event.target.value)}
      onBlur={commit}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        if (event.key === "Enter") {
          event.preventDefault();
          commit();
        } else if (event.key === "Escape" && typed.current !== value) {
          // 打った文字だけを戻す。
          event.preventDefault();
          event.stopPropagation();
          change(sent.current ?? value);
        }
      }}
    />
  );
}
