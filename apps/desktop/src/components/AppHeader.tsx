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
  saving?: boolean;
  onSave: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onStartRecording: () => void;
  onStopRecording: () => void;
  onStartRecognition?: () => void;
  recognitionDisabled?: boolean;
  recognitionDisabledReason?: string;
  onGoHome: () => void;
  onOpenLibraries: () => void;
}

/** Header / AppHeader（APP-01 / APP-02 / APP-06 / APP-09）。 */
export function AppHeader({
  projectName,
  saveLabel,
  recording,
  inputLevel,
  canUndo,
  canRedo,
  undoLabel,
  redoLabel,
  saving = false,
  onSave,
  onUndo,
  onRedo,
  onStartRecording,
  onStopRecording,
  onStartRecognition,
  recognitionDisabled = false,
  recognitionDisabledReason,
  onGoHome,
  onOpenLibraries,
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
        <Button onClick={onGoHome}>ホーム</Button>
        <Button onClick={onOpenLibraries}>ライブラリ</Button>
        {recording ? (
          <Button variant="primary" onClick={onStopRecording}>
            録音停止
          </Button>
        ) : (
          <Button disabled={saving} onClick={onStartRecording}>
            録音開始
          </Button>
        )}
        {onStartRecognition && (
          <Button
            disabled={recognitionDisabled}
            title={recognitionDisabledReason}
            onClick={onStartRecognition}
          >
            文字起こし開始
          </Button>
        )}
        <Button
          disabled={!canUndo || saving}
          title={undoLabel ?? undefined}
          onClick={onUndo}
        >
          元に戻す
        </Button>
        <Button
          disabled={!canRedo || saving}
          title={redoLabel ?? undefined}
          onClick={onRedo}
        >
          やり直す
        </Button>
        <Button variant="primary" disabled={saving} onClick={onSave}>
          {saving ? "保存中…" : "保存"}
        </Button>
      </div>
    </header>
  );
}
