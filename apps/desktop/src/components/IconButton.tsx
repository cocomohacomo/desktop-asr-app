import type { LucideIcon } from "lucide-react";
import type { ButtonHTMLAttributes } from "react";
import styles from "./IconButton.module.css";

export interface IconButtonProps
  extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children"> {
  icon: LucideIcon;
  /** 読み上げ・ツールチップの名前（必須）。 */
  label: string;
  /** 押した状態（切り替え）。 */
  pressed?: boolean;
  /** 枠つき（録音などの主な操作）。 */
  outlined?: boolean;
  tone?: "default" | "recording";
  size?: number;
}

/** 28×28 のアイコンだけのボタン（ui-library.pen の Icon button）。 */
export function IconButton({
  icon: Icon,
  label,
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
    </button>
  );
}
