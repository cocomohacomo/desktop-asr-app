import { Button } from "./Button.tsx";
import styles from "./LeftoverBanner.module.css";

export interface ReadOnlyBannerProps {
  reason: string;
  onSaveAs: () => void;
}

/** 共有ロック等で読み取り専用のとき常時表示（§11 / ADR-0008）。 */
export function ReadOnlyBanner({ reason, onSaveAs }: ReadOnlyBannerProps) {
  return (
    <section className={styles.banner} aria-label="読み取り専用">
      <h2 className={styles.title}>読み取り専用で開いています</h2>
      <p className={styles.summary}>
        {reason} 別名で保存すると編集できます。
      </p>
      <div className={styles.item}>
        <Button variant="primary" onClick={onSaveAs}>
          別名で保存…
        </Button>
      </div>
    </section>
  );
}
