import type { LucideIcon } from "lucide-react";
import type { ButtonHTMLAttributes } from "react";
import styles from "./IconButton.module.css";

export interface IconButtonProps
  extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children"> {
  icon: LucideIcon;
  /** 読み上げ・ツールチップの名前（必須）。 */
  label: string;
  /** アイコンの下に出す短い名前（編集画面のヘッダーだけ。幅に応じて `useHeaderLabels` が出し分ける）。 */
  text?: string;
  /** 狭くなっても最後まで名前を残す主な操作。 */
  main?: boolean;
  /** 押した状態（切り替え）。 */
  pressed?: boolean;
  /** 枠つき（録音などの主な操作）。 */
  outlined?: boolean;
  tone?: "default" | "recording";
  size?: number;
}

/** 28×28 のアイコンのボタン（ui-library.pen の Icon button）。`text` があれば、その下に短い名前を出せる。 */
export function IconButton({
  icon: Icon,
  label,
  text,
  main = false,
  pressed,
  outlined = false,
  tone = "default",
  size = 16,
  className,
  type = "button",
  title,
  ...rest
}: IconButtonProps) {
  const classes = [
    styles.button,
    outlined ? styles.outlined : "",
    pressed ? styles.pressed : "",
    tone === "recording" ? styles.recording : "",
    className ?? "",
  ]
    .filter(Boolean)
    .join(" ");
  return (
    <button
      type={type}
      className={classes}
      aria-label={label}
      aria-pressed={pressed}
      title={title ?? label}
      {...rest}
    >
      <Icon size={size} strokeWidth={1.75} aria-hidden />
      {text && (
        <span className={styles.text} data-command-text={main ? "main" : "sub"} aria-hidden="true">
          {text}
        </span>
      )}
    </button>
  );
}
