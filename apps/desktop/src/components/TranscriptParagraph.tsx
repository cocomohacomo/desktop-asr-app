import type { DocumentView, SegmentView } from "@desktop-asr/contract";
import { memo, type CSSProperties, type MouseEvent, type RefObject } from "react";
import type { CaretMove } from "../app/bodyCaret.ts";
import { compact } from "../app/transcriptExport.ts";
import { NON_TEXT_ATTR } from "../app/documentSelection.ts";
import { lineBlockStarts, type Paragraph } from "../app/paragraphs.ts";
import { ROW_GROUP_ATTR } from "../app/rowGroups.ts";
import { markedTextRuns } from "../app/suggestionMarks.ts";
import type { speakerColorIndex } from "../app/timelineView.ts";
import type { DraftCommits } from "../app/useDrafts.ts";
import type { CrossSelect } from "../app/useCrossSelection.ts";
import { useShortcutHint, useShortcutKeys } from "../app/shortcutHints.tsx";
import type { CaretGoal } from "../app/verticalCaret.ts";
import type { SuggestionUi } from "./paintTextRuns.ts";
import { SegmentText } from "./SegmentText.tsx";
import { SpeakerNameEditor } from "./SpeakerNameEditor.tsx";
import styles from "./Transcript.module.css";
import { tr } from "../i18n.ts";

/** 段落・発話の部品から呼ぶ本文の操作。 */
export interface TranscriptActions {
  commitText: (
    segment: SegmentView,
    text: string,
    starts: readonly number[],
  ) => Promise<boolean>;
  /** 複数行を、キャレット・選択の所へ行ごとの段落として入れる。 */
  insertLines: (text: string) => void;
  join: (host: HTMLElement, direction: -1 | 1, word: boolean) => void;
  move: (move: CaretMove, extend: boolean) => void;
  noteDirty: (segmentId: string, dirty: boolean) => void;
  activate: (segmentId: string) => void;
  editNote: (segmentId: string) => void;
  selectParagraph: (segmentIds: readonly string[], event: MouseEvent) => void;
  startNameEdit: (paragraphId: string) => void;
  renameParagraph: (
    segmentIds: string[],
    original: string | null | "mixed",
    name: string,
  ) => void;
  /** 名前欄を閉じる。revert は Esc（区切ったばかりの段落なら、区切りごと取り消す）。 */
  finishNameEdit: (firstSegmentId: string | undefined, revert?: boolean) => void;
  /** 名前欄が開くまでに打たれた文字を受け取る。 */
  takeTypedName: () => string;
}

/**
 * 呼ぶたびに最新の処理へ取り次ぐ、変わらない操作の組。
 * 部品の中で作ると最初の文書を抱え込むので、部品の外で作る（registerDraft と同じ）。
 */
export function stableActions(
  latest: RefObject<TranscriptActions | null>,
): TranscriptActions {
  return {
    commitText: async (...args) => (await latest.current?.commitText(...args)) ?? false,
    insertLines: (text) => latest.current?.insertLines(text),
    join: (...args) => latest.current?.join(...args),
    move: (...args) => latest.current?.move(...args),
    noteDirty: (...args) => latest.current?.noteDirty(...args),
    activate: (...args) => latest.current?.activate(...args),
    editNote: (...args) => latest.current?.editNote(...args),
    selectParagraph: (...args) => latest.current?.selectParagraph(...args),
    startNameEdit: (...args) => latest.current?.startNameEdit(...args),
    renameParagraph: (...args) => latest.current?.renameParagraph(...args),
    finishNameEdit: (...args) => latest.current?.finishNameEdit(...args),
    takeTypedName: () => latest.current?.takeTypedName() ?? "",
  };
}

/** 発話 1 つ。発話の内容と見た目に関わる値が変わったときだけ描き直す。 */
const TranscriptSegment = memo(function TranscriptSegment({
  segment,
  names,
  spaced,
  isSelected,
  isCurrent,
  showReplaced,
  readOnly,
  silentGone,
  suggestionUi,
  caretGoal,
  crossSelect,
  drafts,
  actions,
}: {
  segment: SegmentView;
  names: ReadonlyMap<string, string>;
  spaced: boolean;
  isSelected: boolean;
  isCurrent: boolean;
  showReplaced: boolean;
  readOnly: boolean;
  silentGone: ReadonlySet<string>;
  suggestionUi: SuggestionUi;
  caretGoal: CaretGoal;
  crossSelect: CrossSelect;
  drafts: DraftCommits;
  actions: TranscriptActions;
}) {
  const proofHint = useShortcutHint(tr("transcriptParagraph.proofHintUseShortcutHint"), "toggleProofread");
  const noteKey = useShortcutKeys("editNote");
  const classes = [
    styles.segment,
    spaced ? styles.spaced : "",
    segment.locked ? styles.locked : "",
    segment.editProtected ? styles.protected : "",
    showReplaced ? styles.replaced : "",
    isSelected ? styles.selected : "",
    isCurrent ? styles.current : "",
  ]
    .filter(Boolean)
    .join(" ");
  const suggestions = segment.suggestions.filter(
    (item) => !silentGone.has(item.id),
  );
  // 覚えておかずに毎回作る: キャレットが外れたときの描き直し（SegmentText の効果）がこれを合図にする。
  const textRuns = markedTextRuns(segment, names, suggestions);
  return (
    <span
      id={`segment-${segment.id}`}
      className={classes}
      data-segment={segment.id}
    >
      <SegmentText
        segment={segment}
        runs={textRuns}
        editable={!readOnly && !segment.locked}
        suggestions={suggestionUi}
        caretGoal={caretGoal}
        crossSelect={crossSelect}
        drafts={drafts}
        onCommit={actions.commitText}
        onDirty={actions.noteDirty}
        onPasteLines={actions.insertLines}
        onJoin={actions.join}
        onMove={actions.move}
        onActivate={actions.activate}
      />
      {segment.reviewed && (
        <span
          className={styles.reviewedMark}
          title={proofHint}
          aria-label={tr("common.proofread")}
          {...{ [NON_TEXT_ATTR]: "" }}
        >
          ✓
        </span>
      )}
      {segment.note && !segment.heading && (
        <button
          type="button"
          className={styles.noteMark}
          tabIndex={-1}
          title={tr("transcriptParagraph.buttonTitle", { note: segment.note, noteKey })}
          aria-label={tr("transcriptParagraph.buttonLabel", { note: segment.note })}
          {...{ [NON_TEXT_ATTR]: "" }}
          onClick={() => actions.editNote(segment.id)}
        >
          ※
        </button>
      )}
      {segment.locked && (
        <span
          className={styles.lockReason}
          {...{ [NON_TEXT_ATTR]: "" }}
        >
          {tr("transcriptParagraph.transcriptSegmentText")}
        </span>
      )}
    </span>
  );
});

/** 1 行に入る文字数の見当。まだ画面に出していないまとまりの高さを見積もるのに使う。 */
const CHARS_PER_LINE = 45;

function lineCount(segments: readonly SegmentView[]): number {
  const chars = segments.reduce((sum, segment) => sum + segment.text.length, 0);
  return Math.max(1, Math.ceil(chars / CHARS_PER_LINE));
}

const linesStyle = (lines: number, gaps = 0) =>
  ({ "--lines": lines, "--gaps": gaps }) as CSSProperties;

type ParagraphProps = Parameters<typeof TranscriptParagraph>[0];

/** 段落のまとまり（表示を省く単位）。中の段落に関わる値が変わったときだけ描き直す。 */
export const ParagraphBlock = memo(function ParagraphBlock({
  paragraphs,
  editingParagraph,
  currentSegmentId,
  ...rest
}: Omit<ParagraphProps, "paragraph" | "editingName"> & {
  paragraphs: readonly Paragraph[];
  /** 名前欄を開いている段落（このまとまりに無ければ null）。 */
  editingParagraph: string | null;
}) {
  const lines = paragraphs.reduce((sum, p) => sum + lineCount(p.segments), 0);
  return (
    <div
      className={[
        styles.paragraphBlock,
        editingParagraph === null ? "" : styles.blockEditing,
      ].join(" ")}
      style={linesStyle(lines, paragraphs.length)}
      {...{ [ROW_GROUP_ATTR]: "" }}
    >
      {paragraphs.map((paragraph) => (
        <TranscriptParagraph
          key={paragraph.id}
          {...rest}
          paragraph={paragraph}
          editingName={editingParagraph === paragraph.id}
          currentSegmentId={
            currentSegmentId !== null &&
            paragraph.segments.some((segment) => segment.id === currentSegmentId)
              ? currentSegmentId
              : null
          }
        />
      ))}
    </div>
  );
});

/** 段落 1 つ（見出し・話者名・発話）。 */
export const TranscriptParagraph = memo(function TranscriptParagraph({
  paragraph,
  names,
  speakers,
  colors,
  showSpeakers,
  readOnly,
  editingName,
  selected,
  currentSegmentId,
  hiddenAutoReplace,
  silentGone,
  suggestionUi,
  caretGoal,
  crossSelect,
  drafts,
  actions,
}: {
  paragraph: Paragraph;
  names: ReadonlyMap<string, string>;
  speakers: DocumentView["speakers"];
  colors: ReturnType<typeof speakerColorIndex>;
  showSpeakers: boolean;
  readOnly: boolean;
  /** 名前欄を開いている。 */
  editingName: boolean;
  selected: ReadonlySet<string>;
  /** キャレットのある発話（この段落に無ければ null）。 */
  currentSegmentId: string | null;
  hiddenAutoReplace: ReadonlySet<string>;
  silentGone: ReadonlySet<string>;
  suggestionUi: SuggestionUi;
  caretGoal: CaretGoal;
  crossSelect: CrossSelect;
  drafts: DraftCommits;
  actions: TranscriptActions;
}) {
  const noteKey = useShortcutKeys("editNote");
  const nameKey = useShortcutKeys("renameSpeaker");
  const ids = paragraph.segments.map((segment) => segment.id);
  const blocks = lineBlockStarts(paragraph.segments);
  const paragraphSelected = ids.every((id) => selected.has(id));
  return (
    <div
      className={[
        styles.paragraph,
        editingName ? styles.paragraphEditing : "",
      ]
        .filter(Boolean)
        .join(" ")}
      data-paragraph={paragraph.id}
    >
      {paragraph.heading && (
        <div className={styles.headingRow}>
        <button
          type="button"
          className={styles.heading}
          tabIndex={-1}
          title={tr("transcriptParagraph.buttonTitle2", { noteKey })}
          {...{ [NON_TEXT_ATTR]: "" }}
          onClick={() => actions.editNote(paragraph.segments[0]!.id)}
        >
          ■{paragraph.heading}
          {paragraph.segments[0]!.note && (
            <span className={styles.headingNote}>:{compact(paragraph.segments[0]!.note)}</span>
          )}
        </button>
        </div>
      )}
      {showSpeakers && editingName && (
        <span className={styles.speakerLabel} {...{ [NON_TEXT_ATTR]: "" }}>
          <SpeakerNameEditor
            initial={
              typeof paragraph.speakerId === "string" &&
              paragraph.speakerId !== "mixed"
                ? paragraph.label
                : ""
            }
            speakers={speakers}
            colors={colors}
            onCommit={(name) => {
              actions.renameParagraph(ids, paragraph.speakerId, name);
              actions.finishNameEdit(ids[0]);
            }}
            takeTyped={actions.takeTypedName}
            onCancel={(escaped) => actions.finishNameEdit(ids[0], escaped)}
          />
        </span>
      )}
      {showSpeakers && !editingName && (
        <button
          type="button"
          title={
            readOnly
              ? undefined
              : tr("transcriptParagraph.buttonTitle3", { nameKey })
          }
          className={styles.speakerLabel}
          tabIndex={-1}
          aria-pressed={paragraphSelected}
          aria-label={tr("transcriptParagraph.buttonLabel2", { label: paragraph.label })}
          {...{ [NON_TEXT_ATTR]: "" }}
          onClick={(e) => {
            actions.selectParagraph(ids, e);
            if (!readOnly && !(e.ctrlKey || e.metaKey || e.shiftKey)) {
              actions.startNameEdit(paragraph.id);
            }
          }}
        >
          <span
            className={styles.speaker}
            style={
              typeof paragraph.speakerId === "string" &&
              colors.has(paragraph.speakerId)
                ? {
                    color: `var(--speaker-${colors.get(paragraph.speakerId)})`,
                  }
                : undefined
            }
          >
            {paragraph.label}
          </span>
          <span className={styles.speakerSep} aria-hidden>
            {" : "}
          </span>
        </button>
      )}
      <div
        className={styles.paragraphText}
        style={
          colors.has(paragraph.speakerId ?? "")
            ? ({
                "--paragraph-speaker": `var(--speaker-${colors.get(paragraph.speakerId ?? "")})`,
              } as CSSProperties)
            : undefined
        }
      >
        {blocks.map((start, block) => (
          <div
            key={paragraph.segments[start]!.id}
            className={blocks.length > 1 ? styles.lineBlock : undefined}
            style={
              blocks.length > 1
                ? linesStyle(lineCount(paragraph.segments.slice(start, blocks[block + 1])))
                : undefined
            }
            {...(blocks.length > 1 ? { [ROW_GROUP_ATTR]: "" } : {})}
          >
            {paragraph.segments.slice(start, blocks[block + 1]).map((segment, i) => (
              <TranscriptSegment
                key={segment.id}
                segment={segment}
                names={names}
                spaced={i > 0 && Boolean(paragraph.spaceBefore[start + i])}
                isSelected={selected.has(segment.id)}
                isCurrent={segment.id === currentSegmentId}
                showReplaced={
                  Boolean(segment.autoReplaced) && !hiddenAutoReplace.has(segment.id)
                }
                readOnly={readOnly}
                silentGone={silentGone}
                suggestionUi={suggestionUi}
                caretGoal={caretGoal}
                crossSelect={crossSelect}
                drafts={drafts}
                actions={actions}
              />
            ))}
          </div>
        ))}
      </div>
    </div>
  );
});
