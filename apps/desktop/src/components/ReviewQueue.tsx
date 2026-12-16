import type { SegmentView } from "@desktop-asr/contract";
import { ArrowDown, BookPlus, X } from "lucide-react";
import { useMemo } from "react";
import {
  nextInOrder,
  REVIEW_LABEL,
  reviewQueues,
  type ReviewKind,
} from "../app/editAssist.ts";
import type { NoticeItem } from "../app/useDocumentSession.ts";
import { IconButton } from "./IconButton.tsx";
import { InfoTip } from "./InfoTip.tsx";
import styles from "./EditAssistPane.module.css";

const REVIEW_HINT: Record<ReviewKind, string> = {
  suggestion:
    "文脈補正・用語の提案です。本文の下線から適用・取り下げできます。",
  autoReplaced:
    "ホットワード・辞書で自動で置き換えた語です。違っていれば本文で直します。",
  unassigned:
    "話者識別で話者を決められなかった発話です。選んで「話者を変更」で割り当てます。",
  locked: "再認識が終わるまで編集できません。",
};

const ORDER: ReviewKind[] = ["suggestion", "autoReplaced", "unassigned", "locked"];

export interface ReviewQueueProps {
  segments: readonly SegmentView[];
  activeSegmentId: string | null;
  onJumpToSegment: (segmentId: string) => void;
  /** 辞書への追加候補（本文の修正から, TermSuggested）。 */
  termSuggestions: NoticeItem[];
  onAcceptTerm: (notice: NoticeItem) => void;
  onDismissTerm: (id: number) => void;
}

/**
 * 確認（ライブラリの提案・自動置換・話者識別・辞書への追加候補）。
 * 種類ごとに件数と「次へ」。本文の今の発話の次から順に巡る。
 */
export function ReviewQueue({
  segments,
  activeSegmentId,
  onJumpToSegment,
  termSuggestions,
  onAcceptTerm,
  onDismissTerm,
}: ReviewQueueProps) {
  const queues = useMemo(() => reviewQueues(segments), [segments]);
  const order = useMemo(() => segments.map((s) => s.id), [segments]);
  const rows = ORDER.filter((kind) => queues[kind].length > 0);
  return (
    <section className={styles.block} aria-label="確認">
      <div className={styles.blockHead}>
        <span className={styles.blockTitle}>
          確認
          <InfoTip label="確認の説明">
            ASR ライブラリの提案・自動置換・話者識別の結果のうち、目で確かめたい発話です。「次へ」で今の発話の次へ移ります。
          </InfoTip>
        </span>
      </div>
      {rows.length === 0 && termSuggestions.length === 0 ? (
        <p className={styles.quiet}>確認が要る発話はありません。</p>
      ) : (
        <ul className={styles.reviewList}>
          {rows.map((kind) => (
            <li key={kind} className={styles.reviewRow}>
              <span className={`${styles.reviewMark} ${styles[`mark_${kind}`]}`} />
              <span className={styles.reviewLabel}>
                {REVIEW_LABEL[kind]}
                <InfoTip label={`${REVIEW_LABEL[kind]}の説明`}>
                  {REVIEW_HINT[kind]}
                </InfoTip>
              </span>
              <span className={styles.reviewCount}>{queues[kind].length}</span>
              <IconButton
                icon={ArrowDown}
                label={`次の「${REVIEW_LABEL[kind]}」へ`}
                onClick={() => {
                  const next = nextInOrder(order, queues[kind], activeSegmentId);
                  if (next) onJumpToSegment(next);
                }}
              />
            </li>
          ))}
          {termSuggestions.map((notice) => (
            <li key={notice.id} className={styles.reviewRow}>
              <span className={`${styles.reviewMark} ${styles.mark_term}`} />
              <span className={styles.reviewLabel} title={notice.message}>
                辞書へ「{notice.term}」
                {notice.wrong ? <span className={styles.wrong}>←{notice.wrong}</span> : null}
              </span>
              <IconButton
                icon={BookPlus}
                label={`「${notice.term}」を辞書に追加`}
                onClick={() => onAcceptTerm(notice)}
              />
              <IconButton
                icon={X}
                label="追加しない"
                onClick={() => onDismissTerm(notice.id)}
              />
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
