import { t } from "../locales/index.ts";
import type { DocumentView } from "@desktop-asr/contract";
import { useMemo, useState, type ReactNode } from "react";
import type { SelectionRecognition } from "../app/bodyEditing.ts";
import { areAdjacent } from "../app/paragraphJoin.ts";
import { halfWidthDigits } from "../app/speakerRename.ts";
import { graphemeSlice } from "../app/textOffsets.ts";
import { speakerColorIndex } from "../app/timelineView.ts";
import styles from "./CaretMenu.module.css";

export type BodyEditAction = "cut" | "copy" | "paste" | "selectAll" | "break" | "split";

/** 音声の前後の切り取り（操作の名前と同じ）。 */
export type TrimAction = "trimBefore" | "trimAfter" | "cancelTrim";

export interface CommandMenuProps {
  document: DocumentView;
  /** 対象の発話（キャレットの発話、範囲選択中はその範囲）。 */
  segmentIds: readonly string[];
  /** 対象の発話のいまの話者（そろっていなければ "mixed"、未割当は null）。 */
  currentSpeaker: string | null | "mixed";
  readOnly: boolean;
  playing: boolean;
  showSpeakers: boolean;
  /** 声紋登録できない理由（できるなら null）。 */
  voiceprintBlocker: string | null;
  /** 操作に割り当てたキーの表示（無ければ空）。 */
  keys: {
    playback: string;
    rename: string;
    proofread?: string;
    note?: string;
    copyAll?: string;
    recognizeAsChunk?: string;
    reRecognize?: string;
    /** `no` 番目の話者（0 は未割当）を割り当てるキー。 */
    speaker: (no: number) => string | undefined;
    manage?: string;
    showSpeakers?: string;
    voiceprint?: string;
    reRecognizeSegments?: string;
    reRecognizeChunks?: string;
    history?: string;
    historyAll?: string;
    copySpeakers?: string;
    export?: string;
    cancel?: string;
    merge?: string;
    breakParagraph?: string;
    splitSpeaker?: string;
  } & { [K in TrimAction]?: string };
  onAssign: (speakerId: string | null) => void;
  onCreate: (name: string) => void;
  onRename: () => void;
  onManageSpeakers: () => void;
  onToggleShowSpeakers: () => void;
  onTogglePlayback: () => void;
  onVoiceprint: () => void;
  onMerge: () => void;
  /** 選んだ文字を認識し直す（文字を選んで開いたときだけ）。 */
  onReRecognizeSelection?: (mode: SelectionRecognition) => void;
  /** 本文の編集（切り取り・コピー・貼り付け・改段落など）。 */
  onEdit?: (action: BodyEditAction) => void;
  /** 文字を選んで開いた。 */
  ranged?: boolean;
  /** 右クリックで開いた（編集の項目を先頭に出す）。 */
  pointer?: boolean;
  onReRecognize: () => void;
  /** 発話の属する区間（チャンク）を、前後の区間を文脈にして再認識する。 */
  onReRecognizeChunks: () => void;
  /** 選んだ発話（キャレットなら その段落）・全文を「話者: 本文」でクリップボードへ。 */
  onCopyWithSpeakers: (scope: "selection" | "all") => void;
  /** 書き出し（テキスト・字幕・Word・CSV）を開く。 */
  onExport?: () => void;
  /** 再認識中の発話なら、その再認識を取り消す（無ければ項目を出さない）。 */
  onCancelReRecognition?: () => void;
  /** 校正済みの印を切り替える（全部が校正済みなら外す）。 */
  onToggleProofread?: () => void;
  /** 見出し・メモを編集する。 */
  onEditNote?: () => void;
  /** この発話の変更履歴を開く。 */
  onShowHistory?: () => void;
  /** プロジェクト全体の変更履歴を開く。 */
  onShowAllHistory?: () => void;
  /** 音声の前後の切り取り（音声のある文書だけ）。 */
  trim?: {
    /** 切り取れない理由。 */
    blocked: string | null;
    /** 保存していない切り取りがある。 */
    active: boolean;
    run: (action: TrimAction) => void;
  };
  onApplySuggestion: (segmentId: string, suggestionId: string) => void;
  onDismissSuggestion: (segmentId: string, suggestionId: string) => void;
}

interface Item {
  key: string;
  section: string;
  label: ReactNode;
  /** 絞り込みに使う文字。 */
  text: string;
  hint?: string;
  swatch?: number;
  current?: boolean;
  disabled?: string | false;
  run: () => void;
  /** Delete で却下できる提案。 */
  dismiss?: () => void;
}

/** 絞り込みの語にいちばん合う項目: 語そのもの、語で始まる、の順。どれでもなければ先頭。 */
function bestMatch(items: readonly Item[], query: string): number {
  const score = (item: Item) => {
    // 新しい話者を作る項目は、ほかに合う項目が無いときだけ。
    if (item.key === "sp-create") return 4;
    const words = item.text.toLowerCase().split(/\s+/);
    if (words[0] === query) return 0;
    if (words[0]?.startsWith(query)) return 1;
    if (words.includes(query)) return 2;
    return 3;
  };
  let at = 0;
  items.forEach((item, index) => {
    if (score(item) < score(items[at]!)) at = index;
  });
  return at;
}

/** 一度に出す提案の数。 */
const MAX_SUGGESTIONS = 6;

/**
 * コマンドメニュー（Ctrl+Space, v3.0 §5）。キャレットの位置に出す。
 * 提案・話者・発話の操作・再生を 1 つの一覧にまとめ、打って絞り込み、↑↓ と Enter で実行する。
 * 一覧に無い名前を打つと、新しい話者にして割り当てる。
 */
export function CommandMenu(props: CommandMenuProps) {
  const { document, segmentIds, readOnly } = props;
  const [filter, setFilter] = useState("");
  /** ↑↓・マウスで選んだ位置（null は絞り込みに合う項目）。 */
  const [active, setActive] = useState<number | null>(null);
  const query = filter.trim().toLowerCase();
  const colors = useMemo(() => speakerColorIndex(document.speakers), [document.speakers]);

  const ids = new Set(segmentIds);
  const targets = document.segments.filter((s) => ids.has(s.id));
  const count = targets.length;
  const locked = targets.some((s) => s.locked);
  const noTarget = count === 0 ? t("commandMenu.noTarget") : false;
  const editBlock = readOnly ? t("common.readOnlyReason") : noTarget;

  const items: Item[] = [];
  const noAudio = document.audio ? false : t("common.noAudio");
  const { onEdit, onReRecognizeSelection } = props;
  const edits: Item[] = [];
  if (onEdit) {
    const edit = (
      action: BodyEditAction,
      label: string,
      text: string,
      hint: string | undefined,
      disabled: string | false,
    ) =>
      edits.push({
        key: `edit-${action}`,
        section: t("commandMenu.editSection"),
        label,
        text,
        ...(hint ? { hint } : {}),
        disabled,
        run: () => onEdit(action),
      });
    const lockedBlock = editBlock || (locked ? t("commandMenu.lockedBlock") : false);
    const unranged = props.ranged ? false : t("commandMenu.unranged");
    edit("cut", t("commandMenu.cut"), t("commandMenu.cutKeywords"), "Ctrl+X", lockedBlock || unranged);
    edit("copy", t("commandMenu.copy"), t("commandMenu.copyKeywords"), "Ctrl+C", unranged);
    edit("paste", t("commandMenu.paste"), t("commandMenu.pasteKeywords"), "Ctrl+V", lockedBlock);
    edit("selectAll", t("commandMenu.selectAll"), t("commandMenu.selectAllKeywords"), "Ctrl+A", false);
    edit(
      "break",
      t("commandMenu.break"),
      t("commandMenu.breakKeywords"),
      props.keys.breakParagraph,
      lockedBlock,
    );
    edit(
      "split",
      t("commandMenu.split"),
      t("commandMenu.splitKeywords"),
      props.keys.splitSpeaker,
      lockedBlock || (props.ranged ? t("commandMenu.splitDeselect") : false),
    );
  }
  if (props.pointer) items.push(...edits);
  if (onReRecognizeSelection) {
    const blocked = editBlock || noAudio || (locked ? t("commandMenu.lockedBlock") : false);
    const chunks = new Set(targets.flatMap((s) => s.chunkIds)).size;
    const joins = count > 1 && chunks > 1;
    items.push({
      key: "recognize-as-chunk",
      section: t("commandMenu.recognizeAsChunkSection"),
      label: t("commandMenu.recognizeAsChunkLabel"),
      text: t("commandMenu.recognizeAsChunkText"),
      hint: props.keys.recognizeAsChunk,
      disabled: blocked,
      run: () => onReRecognizeSelection("chunk"),
    });
    if (joins) {
      items.push({
        key: "join-chunks",
        section: t("commandMenu.recognizeAsChunkSection"),
        label: t("commandMenu.joinChunksLabel", { chunks }),
        text: t("commandMenu.joinChunksText"),
        hint: props.keys.reRecognize,
        disabled: blocked,
        run: () => onReRecognizeSelection("join"),
      });
    }
    items.push({
      key: "rerecognize-selection",
      section: t("commandMenu.recognizeAsChunkSection"),
      label: t("commandMenu.rerecognizeSelectionLabel"),
      text: t("commandMenu.rerecognizeSelectionText"),
      ...(joins ? {} : { hint: props.keys.reRecognize }),
      disabled: blocked,
      run: () => onReRecognizeSelection("text"),
    });
  }
  // 提案
  targets
    .flatMap((segment) => segment.suggestions.map((suggestion) => ({ segment, suggestion })))
    .slice(0, MAX_SUGGESTIONS)
    .forEach(({ segment, suggestion }) => {
      const from = graphemeSlice(segment.text, suggestion.from, suggestion.to);
      items.push({
        key: `sg-${segment.id}-${suggestion.id}`,
        section: t("commandMenu.suggestions"),
        label: (
          <>
            {t("commandMenu.suggestionStart", { from })}<b>{suggestion.replacement}</b>{t("commandMenu.suggestionEnd")}
          </>
        ),
        text: t("commandMenu.suggestionKeywords", { from, replacement: suggestion.replacement }),
        hint: t("commandMenu.hint"),
        disabled: readOnly ? t("common.readOnlyReason") : segment.locked ? t("commandMenu.disabled") : false,
        run: () => props.onApplySuggestion(segment.id, suggestion.id),
        dismiss: readOnly ? undefined : () => props.onDismissSuggestion(segment.id, suggestion.id),
      });
    });
  // 話者
  for (const [index, speaker] of document.speakers.entries()) {
    const no = colors.get(speaker.id) ?? 0;
    items.push({
      key: `sp-${speaker.id}`,
      section: t("commandMenu.assignSpeaker"),
      label: speaker.name,
      text: t("commandMenu.speakerKeywords", { name: speaker.name }),
      hint: props.keys.speaker(index + 1),
      swatch: no,
      current: props.currentSpeaker === speaker.id,
      disabled: editBlock,
      run: () => props.onAssign(speaker.id),
    });
  }
  items.push({
    key: "sp-none",
    section: t("commandMenu.assignSpeaker"),
    label: t("common.unassigned"),
    text: t("commandMenu.spNoneText"),
    hint: props.keys.speaker(0),
    current: props.currentSpeaker === null,
    disabled: editBlock,
    run: () => props.onAssign(null),
  });
  const typed = halfWidthDigits(filter.trim());
  const same = (name: string) => halfWidthDigits(name.trim()).toLowerCase() === typed.toLowerCase();
  if (typed !== "" && !document.speakers.some((s) => same(s.name))) {
    items.push({
      key: "sp-create",
      section: t("commandMenu.assignSpeaker"),
      label: <>{t("commandMenu.spCreateLabel", { typed })}</>,
      text: query,
      disabled: editBlock,
      run: () => props.onCreate(typed),
    });
  }
  items.push(
    {
      key: "rename",
      section: t("common.speaker"),
      label: t("commandMenu.renameLabel"),
      text: t("commandMenu.renameText"),
      hint: props.keys.rename,
      disabled: editBlock,
      run: props.onRename,
    },
    {
      key: "manage",
      section: t("common.speaker"),
      label: t("commandMenu.manageLabel"),
      text: t("commandMenu.manageText"),
      hint: props.keys.manage,
      run: props.onManageSpeakers,
    },
    {
      key: "show",
      section: t("common.speaker"),
      label: props.showSpeakers ? t("commandMenu.hideSpeakerNames") : t("commandMenu.showSpeakerNames"),
      text: t("commandMenu.showText"),
      hint: props.keys.showSpeakers,
      run: props.onToggleShowSpeakers,
    },
  );
  // 発話
  items.push(
    {
      key: "play",
      section: t("commandMenu.playSection"),
      label: props.playing ? t("commandMenu.stopPlayback") : t("commandMenu.playFromHere"),
      text: t("commandMenu.playText"),
      hint: props.keys.playback,
      disabled: noAudio || noTarget,
      run: props.onTogglePlayback,
    },
    {
      key: "voiceprint",
      section: t("commandMenu.playSection"),
      label: t("commandMenu.voiceprintLabel"),
      text: t("commandMenu.voiceprintText"),
      hint: props.keys.voiceprint,
      disabled: props.voiceprintBlocker ?? false,
      run: props.onVoiceprint,
    },
    {
      key: "rerecognize",
      section: t("commandMenu.playSection"),
      label: count > 1 ? t("commandMenu.reRecognizeSelected", { count }) : t("commandMenu.reRecognizeThis"),
      text: t("commandMenu.rerecognizeText"),
      hint: props.keys.reRecognizeSegments,
      disabled: editBlock || noAudio || (locked ? t("commandMenu.lockedBlock") : false),
      run: props.onReRecognize,
    },
    {
      key: "rerecognize-chunks",
      section: t("commandMenu.playSection"),
      label: t("commandMenu.rerecognizeChunksLabel"),
      text: t("commandMenu.rerecognizeChunksText"),
      hint: props.keys.reRecognizeChunks,
      disabled: editBlock || noAudio || (locked ? t("commandMenu.lockedBlock") : false),
      run: props.onReRecognizeChunks,
    },
  );
  if (props.onToggleProofread) {
    const allReviewed = count > 0 && targets.every((s) => s.reviewed);
    items.push({
      key: "proofread",
      section: t("commandMenu.playSection"),
      label: allReviewed
        ? t("commandMenu.proofreadOff")
        : count > 1 ? t("commandMenu.proofreadSelected", { count }) : t("commandMenu.proofreadThis"),
      text: t("commandMenu.proofreadText"),
      hint: props.keys.proofread,
      disabled: editBlock,
      run: props.onToggleProofread,
    });
  }
  if (props.onEditNote) {
    items.push({
      key: "note",
      section: t("commandMenu.playSection"),
      label: t("commandMenu.noteLabel"),
      text: t("commandMenu.noteText"),
      hint: props.keys.note,
      disabled: readOnly ? t("common.readOnlyReason") : count === 0 ? noTarget : false,
      run: props.onEditNote,
    });
  }
  if (props.onShowHistory) {
    items.push({
      key: "history",
      section: t("commandMenu.playSection"),
      label: t("commandMenu.historyLabel"),
      text: t("commandMenu.historyText"),
      hint: props.keys.history,
      disabled: count === 0 ? noTarget : false,
      run: props.onShowHistory,
    });
  }
  if (props.onShowAllHistory) {
    items.push({
      key: "history-all",
      section: t("commandMenu.playSection"),
      label: t("commandMenu.historyAllLabel"),
      text: t("commandMenu.historyAllText"),
      hint: props.keys.historyAll,
      run: props.onShowAllHistory,
    });
  }
  if (props.trim) {
    const { blocked, active, run } = props.trim;
    const trim = (action: TrimAction, label: string, disabled: string | false) =>
      items.push({
        key: action,
        section: t("commandMenu.trimSection"),
        label,
        text: t("commandMenu.trimText"),
        ...(props.keys[action] ? { hint: props.keys[action] } : {}),
        disabled,
        run: () => run(action),
      });
    trim("trimBefore", t("commandMenu.trimBefore"), blocked ?? noTarget);
    trim("trimAfter", t("commandMenu.trimAfter"), blocked ?? noTarget);
    if (active) trim("cancelTrim", t("commandMenu.cancelTrim"), blocked ?? false);
  }
  items.push(
    {
      key: "copy-speakers",
      section: t("commandMenu.playSection"),
      label: count > 1 ? t("commandMenu.copySelectedWithSpeakers", { count }) : t("commandMenu.copyThisWithSpeakers"),
      text: t("commandMenu.copySpeakersText"),
      hint: props.keys.copySpeakers,
      disabled: noTarget,
      run: () => props.onCopyWithSpeakers("selection"),
    },
    {
      key: "copy-all",
      section: t("commandMenu.playSection"),
      label: t("commandMenu.copyAllLabel"),
      text: t("commandMenu.copyAllText"),
      hint: props.keys.copyAll,
      run: () => props.onCopyWithSpeakers("all"),
    },
  );
  if (props.onExport) {
    items.push({
      key: "export",
      section: t("commandMenu.playSection"),
      label: t("commandMenu.exportLabel"),
      text: t("commandMenu.exportText"),
      hint: props.keys.export,
      run: props.onExport,
    });
  }
  if (locked && props.onCancelReRecognition) {
    items.push({
      key: "cancel-rerecognize",
      section: t("commandMenu.playSection"),
      label: t("commandMenu.cancelRerecognizeLabel"),
      text: t("commandMenu.cancelRerecognizeText"),
      hint: props.keys.cancel,
      run: props.onCancelReRecognition,
    });
  }

  if (!props.pointer) items.push(...edits);

  // 結合は範囲を選んだときだけ出す（1 件なら先頭・末尾の Backspace / Delete）。
  if (count >= 2) {
    items.splice(items.findIndex((item) => item.key === "rerecognize"), 0, {
      key: "merge",
      section: t("commandMenu.playSection"),
      label: t("commandMenu.mergeLabel", { count }),
      text: t("commandMenu.mergeText"),
      hint: props.keys.merge,
      disabled:
        editBlock ||
        (areAdjacent(document.segments, ids) ? false : t("commandMenu.mergeDisabled")),
      run: props.onMerge,
    });
  }
  const shown = items.filter(
    (item) => query === "" || item.text.toLowerCase().includes(query) || item.key === "sp-create",
  );
  const selectable = shown.filter((item) => !item.disabled);
  // 絞り込み中は、打った語にいちばん合う項目を最初に選ぶ（見出しの並びは変えない）。
  const best = query === "" ? 0 : bestMatch(selectable, query);
  const activeItem =
    selectable[Math.min(active ?? best, Math.max(0, selectable.length - 1))];

  const step = (delta: number) => {
    if (selectable.length === 0) return;
    const at = activeItem ? selectable.indexOf(activeItem) : 0;
    setActive((at + delta + selectable.length) % selectable.length);
  };

  let lastSection = "";
  return (
    <>
      <input
        className={styles.filter}
        data-autofocus
        value={filter}
        placeholder={t("commandMenu.placeholder")}
        aria-label={t("commandMenu.placeholder")}
        onChange={(event) => {
          setFilter(event.target.value);
          setActive(null);
        }}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            event.preventDefault();
            step(event.key === "ArrowDown" ? 1 : -1);
          } else if (event.key === "Enter") {
            event.preventDefault();
            activeItem?.run();
          } else if (event.key === "Delete" && filter === "" && activeItem?.dismiss) {
            event.preventDefault();
            activeItem.dismiss();
          }
        }}
      />
      <div className={styles.list} role="listbox" aria-label={t("commandMenu.ariaLabel")}>
        {shown.map((item) => {
          const head = item.section !== lastSection ? item.section : null;
          lastSection = item.section;
          const isActive = item === activeItem;
          return (
            <div key={item.key} role="presentation">
              {head && <div className={styles.sectionTitle}>{head}</div>}
              <button
                type="button"
                role="option"
                aria-selected={isActive}
                aria-disabled={Boolean(item.disabled)}
                data-active={isActive}
                className={styles.item}
                disabled={Boolean(item.disabled)}
                title={item.disabled || undefined}
                onMouseEnter={() => {
                  const at = selectable.indexOf(item);
                  if (at >= 0) setActive(at);
                }}
                onClick={item.run}
              >
                {item.swatch !== undefined ? (
                  <span
                    className={styles.swatch}
                    style={{ background: `var(--speaker-${item.swatch})` }}
                    aria-hidden="true"
                  />
                ) : (
                  <span className={styles.swatchSpace} aria-hidden="true" />
                )}
                <span className={styles.name}>{item.label}</span>
                {item.current && <span className={styles.current}>{t("commandMenu.now")}</span>}
                {item.hint && <kbd className={styles.hint}>{item.hint}</kbd>}
              </button>
            </div>
          );
        })}
        {shown.length === 0 && <p className={styles.note}>{t("commandMenu.noMatch")}</p>}
      </div>
      <p className={styles.footer}>{t("commandMenu.keysHint")}</p>
    </>
  );
}
