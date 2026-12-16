import type {
  Command,
  CommandResult,
  DocumentView,
} from "@desktop-asr/contract";
import { graphemeSlice } from "../app/textOffsets.ts";
import { Button } from "./Button.tsx";
import { SegmentActions } from "./SegmentActions.tsx";
import styles from "./CaretMenu.module.css";

export interface QuickActionsProps {
  document: DocumentView;
  segmentIds: readonly string[];
  readOnly: boolean;
  onCommand: (command: Command) => Promise<CommandResult>;
  onClose: () => void;
}

/** 一度に出す提案の数。 */
const MAX_SUGGESTIONS = 6;

/**
 * その場の操作（Alt+Enter, v3.0 §5.3）。キャレットの発話（範囲選択中はその範囲）で使える操作だけを出す。
 * 提案の適用・却下、試聴・声紋登録・結合・話者変更（`SegmentActions`）、再認識。
 */
export function QuickActions({
  document,
  segmentIds,
  readOnly,
  onCommand,
  onClose,
}: QuickActionsProps) {
  const ids = new Set(segmentIds);
  const targets = document.segments.filter((s) => ids.has(s.id));
  const suggestions = targets
    .flatMap((segment) =>
      segment.suggestions.map((suggestion) => ({ segment, suggestion })),
    )
    .slice(0, MAX_SUGGESTIONS);
  const locked = targets.some((s) => s.locked);
  const first = targets[0];
  const last = targets.at(-1);

  if (targets.length === 0) {
    return <p className={styles.note}>本文にキャレットを置いてから使ってください。</p>;
  }

  return (
    <>
      {suggestions.length > 0 && (
        <div className={styles.section}>
          <span className={styles.sectionTitle}>提案</span>
          {suggestions.map(({ segment, suggestion }, index) => (
            <div key={`${segment.id}-${suggestion.id}`} className={styles.suggestion}>
              <span className={styles.suggestionText}>
                「{graphemeSlice(segment.text, suggestion.from, suggestion.to)}」→「
                {suggestion.replacement}」
              </span>
              <Button
                data-autofocus={index === 0 ? true : undefined}
                disabled={readOnly || segment.locked}
                onClick={() =>
                  void onCommand({
                    type: "ApplySuggestion",
                    baseDocRevision: document.docRevision,
                    segmentId: segment.id,
                    suggestionId: suggestion.id,
                  }).then(onClose)
                }
              >
                適用
              </Button>
              <Button
                disabled={readOnly}
                onClick={() =>
                  void onCommand({
                    type: "DismissSuggestion",
                    segmentId: segment.id,
                    suggestionId: suggestion.id,
                  })
                }
              >
                却下
              </Button>
            </div>
          ))}
        </div>
      )}
      <SegmentActions
        document={document}
        selected={ids}
        readOnly={readOnly}
        onCommand={onCommand}
        onClear={onClose}
      />
      <div className={styles.section}>
        <Button
          disabled={readOnly || locked || !first || !last || !document.audio}
          title={
            locked
              ? "再認識中の発話が含まれています"
              : "この発話（範囲）の音声をもう一度認識します"
          }
          onClick={() => {
            if (!first || !last) return;
            void onCommand({
              type: "ReRecognizeRange",
              from: first.start,
              to: last.end,
            }).then(onClose);
          }}
        >
          再認識
        </Button>
        {locked && <p className={styles.note}>再認識でロック中の発話があります。終わるまで編集できません。</p>}
      </div>
    </>
  );
}
