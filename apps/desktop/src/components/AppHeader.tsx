import { Button } from "./Button.tsx";
import styles from "./AppHeader.module.css";

export interface AppHeaderProps {
  projectName: string;
  saveLabel: string;
  canUndo: boolean;
  canRedo: boolean;
  undoLabel: string | null;
  redoLabel: string | null;
  onSave: () => void;
  onUndo: () => void;
  onRedo: () => void;
}

/** Header / AppHeader（APP-01）。 */
export function AppHeader({
  projectName,
  saveLabel,
  canUndo,
  canRedo,
  undoLabel,
  redoLabel,
  onSave,
  onUndo,
  onRedo,
}: AppHeaderProps) {
  return (
    <header className={styles.header}>
      <h1 className={styles.title}>{projectName}</h1>
      <span className={styles.meta}>{saveLabel}</span>
      <div className={styles.spacer} />
      <div className={styles.actions}>
        <Button disabled={!canUndo} title={undoLabel ?? undefined} onClick={onUndo}>
          元に戻す
        </Button>
        <Button disabled={!canRedo} title={redoLabel ?? undefined} onClick={onRedo}>
          やり直す
        </Button>
        <Button variant="primary" onClick={onSave}>
          保存
        </Button>
      </div>
    </header>
  );
}
