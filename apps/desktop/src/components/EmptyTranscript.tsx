import { CalendarClock, Captions, FileAudio, Mic, type LucideIcon } from "lucide-react";
import styles from "./EmptyTranscript.module.css";
import { tr } from "../i18n.ts";

interface StartCardProps {
  icon: LucideIcon;
  title: string;
  note: string;
  /** 押せない理由（あれば押せない）。 */
  blocked?: string;
  recording?: boolean;
  onClick: () => void;
}

function StartCard({ icon: Icon, title, note, blocked, recording = false, onClick }: StartCardProps) {
  return (
    <button
      type="button"
      className={`${styles.card} ${recording ? styles.recording : ""}`}
      disabled={blocked !== undefined}
      title={blocked}
      onClick={onClick}
    >
      <span className={styles.icon}>
        <Icon size={28} strokeWidth={1.6} aria-hidden />
      </span>
      <strong>{title}</strong>
      <span className={styles.note}>{blocked ?? note}</span>
    </button>
  );
}

export interface EmptyTranscriptProps {
  hasAudio: boolean;
  /** 録音・読み込みを始められない理由（読み取り専用・保存中・認識中）。 */
  startBlocked: string | undefined;
  /** 文字起こしを始められない理由。 */
  recognitionDisabledReason: string | undefined;
  /** 録音するもの（「マイクの音」など）。 */
  source: string;
  onRecord: () => void;
  /** 録音を予約する（使えないときは渡さない）。 */
  onReserve?: () => void;
  onImport: () => void;
  onRecognize: () => void;
}

/**
 * 本文がまだ無いときの、最初の操作のカード。空の文書では録音・予約・ファイルの読み込み、
 * 音声だけがある文書（文字起こしの前に閉じた・始められなかった）では文字起こしを出す。
 */
export function EmptyTranscript(props: EmptyTranscriptProps) {
  const { hasAudio, startBlocked } = props;
  return (
    <div className={styles.empty}>
      <div className={styles.cards}>
        {hasAudio ? (
          <StartCard
            icon={Captions}
            title={tr("emptyTranscript.title")}
            note={tr("emptyTranscript.note")}
            blocked={props.recognitionDisabledReason}
            onClick={props.onRecognize}
          />
        ) : (
          <>
            <StartCard
              icon={Mic}
              title={tr("emptyTranscript.title2")}
              note={tr("emptyTranscript.note2", { source: props.source })}
              blocked={startBlocked}
              recording
              onClick={props.onRecord}
            />
            {props.onReserve && (
              <StartCard
                icon={CalendarClock}
                title={tr("common.reserveRecording")}
                note={tr("emptyTranscript.note3")}
                blocked={startBlocked}
                onClick={props.onReserve}
              />
            )}
            <StartCard
              icon={FileAudio}
              title={tr("emptyTranscript.title3")}
              note={tr("emptyTranscript.note4")}
              blocked={startBlocked}
              onClick={props.onImport}
            />
          </>
        )}
      </div>
    </div>
  );
}
