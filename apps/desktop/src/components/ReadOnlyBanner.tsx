import { t } from "../locales/index.ts";
import { Lock } from "lucide-react";
import { Button } from "./Button.tsx";
import styles from "./ReadOnlyBanner.module.css";

export interface ReadOnlyBannerProps {
  reason: string;
  onSaveAs: () => void;
}

/** 共有ロック等で読み取り専用のとき常時表示（§11 / ADR-0008）。1 行の帯。 */
export function ReadOnlyBanner({ reason, onSaveAs }: ReadOnlyBannerProps) {
  return (
    <section className={styles.banner} aria-label={t("readOnlyBanner.ariaLabel")}>
      <Lock size={14} aria-hidden="true" />
      <strong className={styles.title}>{t("readOnlyBanner.ariaLabel")}</strong>
      <span className={styles.reason} title={reason}>
        {t("readOnlyBanner.message", { reason })}
      </span>
      <Button onClick={onSaveAs}>{t("readOnlyBanner.saveAs")}</Button>
    </section>
  );
}
