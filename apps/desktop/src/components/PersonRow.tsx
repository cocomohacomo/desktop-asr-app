import { ChevronDown, ChevronRight, type LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { InlineField } from "./InlineField.tsx";
import { IconButton } from "./IconButton.tsx";
import styles from "./PersonRow.module.css";
import { tr } from "../i18n.ts";

/**
 * 話者と声紋の一覧の 1 行。左から、名前（その場で直す）・数・状態のボタン・消す・詳しい操作。
 * 2 つの一覧で同じ並びにする。めったに使わない操作は、▸ で行の下に開く。
 */
export function PersonRow({
  name,
  nameLabel,
  mark,
  figure,
  figureTitle,
  disabled,
  onRename,
  children,
  remove,
  open,
  onToggle,
  details,
  rowId,
}: {
  name: string;
  nameLabel: string;
  /** 名前の前の印（話者の色・声紋の絵）。 */
  mark: ReactNode;
  /** 名前の後ろの数（null なら出さず、名前に幅を譲る）。 */
  figure: string | null;
  figureTitle: string;
  disabled: boolean;
  onRename: (name: string) => Promise<boolean>;
  /** 状態のボタン。 */
  children: ReactNode;
  remove: { icon: LucideIcon; label: string; tip: string; disabled: boolean; onClick: () => void };
  open: boolean;
  onToggle: () => void;
  details: ReactNode;
  rowId?: string;
}) {
  return (
    <li className={styles.item} id={rowId}>
      <div className={styles.row}>
        {mark}
        <InlineField value={name} label={nameLabel} title={name} required disabled={disabled} onCommit={onRename} />
        {figure !== null && (
          <span className={styles.figure} title={figureTitle}>
            {figure}
          </span>
        )}
        {children}
        <IconButton
          icon={remove.icon}
          label={remove.label}
          tip={remove.tip}
          disabled={remove.disabled}
          onClick={remove.onClick}
        />
        <IconButton
          icon={open ? ChevronDown : ChevronRight}
          label={tr("personRow.details", { name })}
          aria-expanded={open}
          onClick={onToggle}
        />
      </div>
      {open && <div className={styles.details}>{details}</div>}
    </li>
  );
}
