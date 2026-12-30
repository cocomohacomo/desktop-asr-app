import { t } from "../locales/index.ts";
import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import styles from "./CommandCard.module.css";

export interface CommandCardProps {
  icon: LucideIcon;
  text: string;
  /** 読み上げの名前（キーつき）。無ければ `text`。 */
  label?: string;
  tip?: string;
  pressed?: boolean;
  disabled?: boolean;
  onClick: () => void;
}

/** 押すとすぐ行うコマンドのカード（サイドメニューのパネル）。値を変える設定は、カードにせず一覧に並べる。 */
export function CommandCard({ icon: Icon, text, label = text, tip, pressed, disabled, onClick }: CommandCardProps) {
  return (
    <button
      type="button"
      className={styles.card}
      aria-label={label}
      aria-pressed={pressed}
      title={tip ? `${label}\n${tip}` : label}
      disabled={disabled}
      onClick={onClick}
    >
      <Icon size={18} strokeWidth={1.75} aria-hidden />
      <span>{text}</span>
    </button>
  );
}

export function CommandCards({ children }: { children: ReactNode }) {
  return (
    <div className={styles.cards} role="group" aria-label={t("commandCard.commandCardsAriaLabel")}>
      {children}
    </div>
  );
}
