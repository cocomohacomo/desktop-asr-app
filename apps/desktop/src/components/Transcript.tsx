import type {
  Command,
  DocumentView,
  PartialView,
  SegmentView,
  SuggestionView,
} from "@desktop-asr/contract";
import {
  useEffect,
  useMemo,
  useState,
  type KeyboardEvent,
} from "react";
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import styles from "./Transcript.module.css";

export interface TranscriptProps {
  document: DocumentView | null;
  partial: PartialView | null;
  readOnly?: boolean;
  focusSegmentId?: string | null;
  /** FinalCommitted 追従。利用者がスクロールしたら親が clear する。 */
  followSegmentId?: string | null;
  onUserScrollTranscript?: () => void;
  onActiveSegment?: (segmentId: string | null) => void;
  onCommand: (command: Command) => Promise<{ status: string; code?: string }>;
}

function primarySpeaker(
  segment: SegmentView,
  names: Map<string, string>,
): string {
  const first = segment.speakerSpans[0]?.speakerId;
  if (!first) return "未割当";
  return names.get(first) ?? "話者";
}

function formatStart(samples: number, rate: number): string {
  const total = Math.floor(samples / rate);
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

function groupSuggestions(
  suggestions: SuggestionView[],
): Map<string, SuggestionView[]> {
  const groups = new Map<string, SuggestionView[]>();
  for (const suggestion of suggestions) {
    const key = `${suggestion.from}:${suggestion.to}`;
    const list = groups.get(key) ?? [];
    list.push(suggestion);
    groups.set(key, list);
  }
  return groups;
}

function excerpt(text: string, from: number, to: number): string {
  return [...text].slice(from, to).join("");
}

/** Editor / Transcript（APP-04 編集・分割・結合・話者・提案）。 */
export function Transcript({
  document,
  partial,
  readOnly = false,
  focusSegmentId = null,
  followSegmentId = null,
  onUserScrollTranscript,
  onActiveSegment,
  onCommand,
}: TranscriptProps) {
  const rate = document?.audio?.sampleRate ?? 16_000;
  const names = useMemo(
    () =>
      new Map((document?.speakers ?? []).map((s) => [s.id, s.name] as const)),
    [document?.speakers],
  );
  const [editingId, setEditingId] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const [hiddenAutoReplace, setHiddenAutoReplace] = useState<Set<string>>(
    () => new Set(),
  );
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [confirmMerge, setConfirmMerge] = useState(false);
  const [silentGone, setSilentGone] = useState<Set<string>>(() => new Set());

  useEffect(() => {
    if (!editingId || !document) return;
    const stillThere = document.segments.some((s) => s.id === editingId);
    if (!stillThere) {
      setEditingId(null);
      setDraft("");
    }
  }, [document, editingId]);

  useEffect(() => {
    if (!focusSegmentId) return;
    const el = window.document.getElementById(`segment-${focusSegmentId}`);
    el?.scrollIntoView({ block: "center", behavior: "smooth" });
  }, [focusSegmentId]);

  useEffect(() => {
    if (!followSegmentId) return;
    const el = window.document.getElementById(`segment-${followSegmentId}`);
    el?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [followSegmentId]);

  const clearAutoReplaceHints = () => {
    setHiddenAutoReplace(new Set());
  };

  const beginEdit = (segment: SegmentView) => {
    if (readOnly || segment.locked) return;
    clearAutoReplaceHints();
    setEditingId(segment.id);
    setDraft(segment.text);
  };

  const cancelEdit = () => {
    setEditingId(null);
    setDraft("");
  };

  const commitEdit = async (segment: SegmentView) => {
    if (!document || draft === segment.text) {
      cancelEdit();
      return;
    }
    const cleaned = draft.replaceAll("\n", "");
    const result = await onCommand({
      type: "CommitSegmentEdit",
      baseDocRevision: document.docRevision,
      ops: [
        {
          kind: "replace",
          range: {
            start: { segmentId: segment.id, offset: 0 },
            end: {
              segmentId: segment.id,
              offset: [...segment.text].length,
            },
          },
          text: cleaned,
        },
      ],
    });
    if (result.status === "rejected") return;
    setEditingId(null);
    setDraft("");
    clearAutoReplaceHints();
  };

  const onEditorKeyDown = (
    event: KeyboardEvent<HTMLTextAreaElement>,
    segment: SegmentView,
  ) => {
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      void commitEdit(segment);
    } else if (event.key === "Escape") {
      event.preventDefault();
      cancelEdit();
    }
  };

  const toggleSelect = (segmentId: string) => {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(segmentId)) next.delete(segmentId);
      else next.add(segmentId);
      const active = [...next].at(-1) ?? null;
      onActiveSegment?.(active);
      return next;
    });
  };

  const splitSelected = async () => {
    if (!document || selected.size !== 1) return;
    const segmentId = [...selected][0]!;
    const segment = document.segments.find((s) => s.id === segmentId);
    if (!segment) return;
    const offset = Math.floor([...segment.text].length / 2);
    clearAutoReplaceHints();
    await onCommand({
      type: "SplitSegment",
      baseDocRevision: document.docRevision,
      at: { segmentId, offset },
    });
    setSelected(new Set());
  };

  const assignSpeaker = async (speakerId: string | null) => {
    if (!document || selected.size === 0) return;
    clearAutoReplaceHints();
    await onCommand({
      type: "AssignSpeaker",
      baseDocRevision: document.docRevision,
      target: { kind: "segments", segmentIds: [...selected] },
      speakerId,
    });
  };

  return (
    <section className={styles.pane} aria-label="本文">
      <div className={styles.toolbar}>
        <span>本文 · Enter 確定 / Esc 破棄 · 提案は明示適用</span>
        <span className={styles.toolbarActions}>
          <Button
            disabled={readOnly || selected.size !== 1}
            onClick={() => void splitSelected()}
          >
            分割
          </Button>
          <Button
            disabled={readOnly || selected.size < 2}
            onClick={() => setConfirmMerge(true)}
          >
            結合
          </Button>
          {(document?.speakers ?? []).map((speaker) => (
            <Button
              key={speaker.id}
              disabled={readOnly || selected.size === 0}
              onClick={() => void assignSpeaker(speaker.id)}
            >
              {speaker.name}
            </Button>
          ))}
          <Button
            disabled={readOnly || selected.size === 0}
            onClick={() => void assignSpeaker(null)}
          >
            未割当
          </Button>
        </span>
      </div>
      <div
        className={styles.body}
        onScroll={() => onUserScrollTranscript?.()}
      >
        {(document?.segments ?? []).map((segment) => {
          const editing = editingId === segment.id;
          const showReplaced =
            Boolean(segment.autoReplaced) &&
            !hiddenAutoReplace.has(segment.id) &&
            !editing;
          const classes = [
            styles.segment,
            segment.locked ? styles.locked : "",
            segment.editProtected ? styles.protected : "",
            showReplaced ? styles.replaced : "",
            selected.has(segment.id) ? styles.selected : "",
          ]
            .filter(Boolean)
            .join(" ");
          const groups = groupSuggestions(
            segment.suggestions.filter((s) => !silentGone.has(s.id)),
          );
          return (
            <article
              id={`segment-${segment.id}`}
              key={segment.id}
              className={classes}
            >
              <span className={styles.time}>
                <input
                  type="checkbox"
                  checked={selected.has(segment.id)}
                  aria-label={`${segment.id} を選択`}
                  disabled={readOnly || Boolean(editingId)}
                  onChange={() => toggleSelect(segment.id)}
                />{" "}
                {formatStart(segment.start, rate)}
              </span>
              <span className={styles.speaker}>
                {primarySpeaker(segment, names)}
              </span>
              <div>
                {editing ? (
                  <>
                    <textarea
                      className={styles.editor}
                      value={draft}
                      aria-label="Segment を編集"
                      onChange={(e) => setDraft(e.target.value)}
                      onKeyDown={(e) => onEditorKeyDown(e, segment)}
                      autoFocus
                    />
                    <div className={styles.actions}>
                      <Button
                        variant="primary"
                        onClick={() => void commitEdit(segment)}
                      >
                        確定（Enter）
                      </Button>
                      <Button onClick={cancelEdit}>破棄（Esc）</Button>
                    </div>
                    <p className={styles.help}>
                      未確定中は他の Segment へ移らず、ここで確定か破棄してください。
                    </p>
                  </>
                ) : (
                  <p
                    className={styles.text}
                    tabIndex={readOnly || segment.locked ? -1 : 0}
                    role="button"
                    aria-label="Segment を編集"
                    onDoubleClick={() => beginEdit(segment)}
                    onKeyDown={(event) => {
                      if (readOnly || segment.locked) return;
                      if (event.key === "Enter" || event.key === "F2") {
                        event.preventDefault();
                        beginEdit(segment);
                      }
                    }}
                    title={
                      segment.locked
                        ? "再認識中のため編集できません"
                        : "Enter / F2、またはダブルクリックで編集"
                    }
                  >
                    {segment.text}
                  </p>
                )}
                {showReplaced && segment.autoReplaced && (
                  <span className={styles.hint}>
                    自動で
                    {segment.autoReplaced.kind === "normalized"
                      ? "正文化"
                      : "補正"}
                    しました（Undoで戻せます）
                  </span>
                )}
                {[...groups.entries()].map(([key, items]) => {
                  const sample = items[0]!;
                  return (
                    <div key={key} className={styles.suggestions}>
                      {items.map((suggestion) => (
                        <span key={suggestion.id} className={styles.chip}>
                          提案: 「
                          {excerpt(
                            segment.text,
                            suggestion.from,
                            suggestion.to,
                          )}
                          」→「{suggestion.replacement}」（{suggestion.kind}）
                          <Button
                            variant="primary"
                            disabled={!document || segment.locked}
                            onClick={() => {
                              if (!document) return;
                              clearAutoReplaceHints();
                              void onCommand({
                                type: "ApplySuggestion",
                                baseDocRevision: document.docRevision,
                                segmentId: segment.id,
                                suggestionId: suggestion.id,
                              }).then((result) => {
                                if (
                                  result.status === "rejected" &&
                                  result.code === "UnknownItem"
                                ) {
                                  setSilentGone((current) =>
                                    new Set(current).add(suggestion.id),
                                  );
                                }
                              });
                            }}
                          >
                            適用
                          </Button>
                          <Button
                            disabled={!document || segment.locked}
                            onClick={() => {
                              clearAutoReplaceHints();
                              void onCommand({
                                type: "DismissSuggestion",
                                segmentId: segment.id,
                                suggestionId: suggestion.id,
                              }).then((result) => {
                                if (
                                  result.status === "rejected" &&
                                  result.code === "UnknownItem"
                                ) {
                                  setSilentGone((current) =>
                                    new Set(current).add(suggestion.id),
                                  );
                                }
                              });
                            }}
                          >
                            取り下げ
                          </Button>
                        </span>
                      ))}
                      {items.length > 1 && (
                        <span className={styles.hint}>
                          同じ箇所の候補 {items.length} 件（{sample.from}–
                          {sample.to}）
                        </span>
                      )}
                    </div>
                  );
                })}
              </div>
            </article>
          );
        })}
        {partial && (
          <article
            className={`${styles.segment} ${styles.partial}`}
            aria-live="polite"
          >
            <span className={styles.time}>—</span>
            <span className={styles.speaker}>認識中</span>
            <p className={styles.partialText}>{partial.text}</p>
          </article>
        )}
      </div>

      {confirmMerge && (
        <ConfirmDialog
          title="選択した Segment を結合します"
          body={
            `対象 ${selected.size} 件を 1 つの Segment に結合します。\n` +
            "この操作は Undo で戻せます。再認識中の Segment は結合できません。"
          }
          confirmLabel="結合する"
          onCancel={() => setConfirmMerge(false)}
          onConfirm={() => {
            setConfirmMerge(false);
            if (!document) return;
            clearAutoReplaceHints();
            void onCommand({
              type: "MergeSegments",
              baseDocRevision: document.docRevision,
              segmentIds: [...selected],
            }).then(() => setSelected(new Set()));
          }}
        />
      )}
    </section>
  );
}
