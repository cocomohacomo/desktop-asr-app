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
    <section className={styles.banner} aria-label="読み取り専用">
      <Lock size={14} aria-hidden="true" />
      <strong className={styles.title}>読み取り専用</strong>
      <span className={styles.reason} title={reason}>
        {reason} 別名で保存すると編集できます。
      </span>
      <Button onClick={onSaveAs}>別名で保存…</Button>
    </section>
  );
}
