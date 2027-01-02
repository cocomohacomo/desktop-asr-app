import { Lock } from "lucide-react";
import { Button } from "./Button.tsx";
import styles from "./ReadOnlyBanner.module.css";
import { tr } from "../i18n.ts";

export interface ReadOnlyBannerProps {
  reason: string;
  onSaveAs: () => void;
}

/** 共有ロック等で読み取り専用のとき常時表示（§11 / ADR-0008）。1 行の帯。 */
export function ReadOnlyBanner({ reason, onSaveAs }: ReadOnlyBannerProps) {
  return (
    <section className={styles.banner} aria-label={tr("common.readOnly")}>
      <Lock size={14} aria-hidden="true" />
      <strong className={styles.title}>{tr("common.readOnly")}</strong>
      <span className={styles.reason} title={reason}>
        {tr("readOnlyBanner.text", { reason })}
      </span>
      <Button onClick={onSaveAs}>{tr("readOnlyBanner.text2")}</Button>
    </section>
  );
}
