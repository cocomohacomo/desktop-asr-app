import { Button } from "./Button.tsx";
import styles from "./AppHeader.module.css";

export interface AppHeaderProps {
  projectName: string;
  saveLabel: string;
  recording: boolean;
  inputLevel: number;
  canUndo: boolean;
  canRedo: boolean;
  undoLabel: string | null;
  redoLabel: string | null;
  onSave: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onStartRecording: () => void;
  onStopRecording: () => void;
}

/** Header / AppHeader（APP-01 / APP-02）。 */
export function AppHeader({
  projectName,
  saveLabel,
  recording,
  inputLevel,
  canUndo,
  canRedo,
  undoLabel,
  redoLabel,
  onSave,
  onUndo,
  onRedo,
  onStartRecording,
  onStopRecording,
}: AppHeaderProps) {
  const levelPct = Math.round(Math.min(1, Math.max(0, inputLevel)) * 100);
  return (
    <header className={styles.header}>
      <h1 className={styles.title}>{projectName}</h1>
      <span className={styles.meta}>{saveLabel}</span>
      {recording && (
        <span
          className={styles.level}
          title={`入力レベル ${levelPct}%`}
          aria-label={`入力レベル ${levelPct}%`}
        >
          <span
            className={styles.levelFill}
            style={{ width: `${levelPct}%` }}
          />
        </span>
      )}
      <div className={styles.spacer} />
      <div className={styles.actions}>
        {recording ? (
          <Button variant="primary" onClick={onStopRecording}>
            録音停止
          </Button>
        ) : (
          <Button onClick={onStartRecording}>録音開始</Button>
        )}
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
