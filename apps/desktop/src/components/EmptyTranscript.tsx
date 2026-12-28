import { Button } from "./Button.tsx";
import styles from "./Transcript.module.css";

/** 本文がまだ無いときの案内と、最初の操作のボタン。 */
export function EmptyTranscript({
  hasAudio,
  recordDisabled,
  recognitionDisabledReason,
  onRecord,
  onRecognize,
}: {
  hasAudio: boolean;
  /** 録音を始められない（読み取り専用・保存中・認識中）。 */
  recordDisabled: boolean;
  /** 文字起こしを始められない理由。 */
  recognitionDisabledReason: string | undefined;
  onRecord: () => void;
  onRecognize: () => void;
}) {
  return (
    <div className={styles.empty}>
      <p>
        {hasAudio
          ? "まだ文字起こししていません。"
          : "音声がありません。録音を始めるか、ホームの「音声から作成」で取り込みます。"}
      </p>
      {hasAudio ? (
        <Button
          variant="primary"
          disabled={recognitionDisabledReason !== undefined}
          title={recognitionDisabledReason}
          onClick={onRecognize}
        >
          文字起こしを始める
        </Button>
      ) : (
        <Button variant="primary" disabled={recordDisabled} onClick={onRecord}>
          録音を始める
        </Button>
      )}
    </div>
  );
}
