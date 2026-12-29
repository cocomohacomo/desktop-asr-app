import type { LucideIcon } from "lucide-react";
import type { ButtonHTMLAttributes } from "react";
import styles from "./IconButton.module.css";

export interface IconButtonProps
  extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children"> {
  icon: LucideIcon;
  /** 読み上げ・ツールチップの名前（必須）。 */
  label: string;
  /** ツールチップの 2 行目。初めての人に、押すと何が起きるかを伝える。 */
  tip?: string;
  /** アイコンに添える短い名前。外側の `data-command-labels` が、下（all）・横（row）に出すかを決める。 */
  text?: string;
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
  tip,
  text,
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
      title={title ?? (tip ? `${label}\n${tip}` : label)}
      {...rest}
    >
      <Icon size={size} strokeWidth={1.75} aria-hidden />
      {text && (
        <span className={styles.text} data-command-text="" aria-hidden="true">
          {text}
        </span>
      )}
    </button>
  );
}
