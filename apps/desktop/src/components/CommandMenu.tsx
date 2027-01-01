import type { DocumentView, LoopMode } from "@desktop-asr/contract";
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { SelectionRecognition } from "../app/bodyEditing.ts";
import { areAdjacent } from "../app/paragraphJoin.ts";
import { halfWidthDigits } from "../app/speakerRename.ts";
import { graphemeSlice } from "../app/textOffsets.ts";
import { speakerColorIndex } from "../app/timelineView.ts";
import styles from "./CaretMenu.module.css";
import { LOOP_LABEL } from "../app/playbackMode.ts";
import { SHORTCUT_NOTES } from "../app/shortcutNotes.ts";
import { tr } from "../i18n.ts";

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
  /** 今のくり返しのしかた（「ここから再生」の名前に出す）。 */
  loopMode: LoopMode;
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

/** 項目に載せたときの説明（キーの一覧と同じ）。 */
const NOTES: Record<string, string> = {
  "edit-break": SHORTCUT_NOTES.breakParagraph,
  "edit-split": SHORTCUT_NOTES.splitSpeaker,
  "recognize-as-chunk": SHORTCUT_NOTES.recognizeAsChunk,
  "rerecognize-selection": SHORTCUT_NOTES.reRecognizeSelection,
  "join-chunks": SHORTCUT_NOTES.reRecognizeSelection,
  rename: SHORTCUT_NOTES.renameSpeaker,
  manage: SHORTCUT_NOTES.manageSpeakers,
  show: SHORTCUT_NOTES.toggleSpeakerNames,
  play: SHORTCUT_NOTES.togglePlayback,
  voiceprint: SHORTCUT_NOTES.enrollVoiceprint,
  rerecognize: SHORTCUT_NOTES.reRecognizeSegments,
  "rerecognize-chunks": SHORTCUT_NOTES.reRecognizeChunks,
  proofread: SHORTCUT_NOTES.toggleProofread,
  note: SHORTCUT_NOTES.editNote,
  history: SHORTCUT_NOTES.changeHistory,
  "history-all": SHORTCUT_NOTES.changeHistoryAll,
  trimBefore: SHORTCUT_NOTES.trimBefore,
  trimAfter: SHORTCUT_NOTES.trimAfter,
  cancelTrim: SHORTCUT_NOTES.cancelTrim,
  "copy-speakers": SHORTCUT_NOTES.copyWithSpeakers,
  "copy-all": SHORTCUT_NOTES.copyAll,
  export: SHORTCUT_NOTES.exportText,
  "cancel-rerecognize": SHORTCUT_NOTES.cancelReRecognition,
  merge: SHORTCUT_NOTES.mergeSegments,
};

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

/** 絞り込んでいないときに「▶」の中へまとめる項目（それ以外は最初の一覧にそのまま出す）。 */
const GROUP_OF: Record<string, string> = {
  rename: tr("commandMenu.moreSpeaker"),
  manage: tr("commandMenu.moreSpeaker"),
  show: tr("commandMenu.moreSpeaker"),
  voiceprint: tr("commandMenu.moreSpeaker"),
  history: tr("common.changeHistory"),
  "history-all": tr("common.changeHistory"),
  trimBefore: tr("commandMenu.trimSection"),
  trimAfter: tr("commandMenu.trimSection"),
  cancelTrim: tr("commandMenu.trimSection"),
  "copy-speakers": tr("commandMenu.moreOutput"),
  "copy-all": tr("commandMenu.moreOutput"),
  export: tr("commandMenu.moreOutput"),
};

/**
 * 並べる順（文字起こしの操作を先に）。文字を選んでいればその再認識、提案、話者、再認識、
 * セグメントの操作の順で、ほかは後ろ。切り取り・コピー・貼り付けは、いちばん下の 1 行に置く。
 */
const ORDER = [
  "recognize-as-chunk",
  "join-chunks",
  "rerecognize-selection",
  "sg-",
  "sp-",
  "cancel-rerecognize",
  "rerecognize",
  "rerecognize-chunks",
  "merge",
  "play",
  "edit-break",
  "edit-split",
  "proofread",
  "note",
];
function orderOf(key: string): number {
  const at = ORDER.findIndex((k) => (k.endsWith("-") ? key.startsWith(k) : key === k));
  return at < 0 ? ORDER.length : at;
}

/** 下の 1 行に小さく並べる、どのアプリにもある編集。 */
const PLAIN_EDITS = new Set(["edit-cut", "edit-copy", "edit-paste", "edit-selectAll"]);

/** 最初の一覧に札で並べる話者の数（多ければ、残りを「▶」の中へ）。 */
const INLINE_SPEAKERS = 6;

/** 最初の一覧にそのまま並べる提案の数（多ければ「▶」の中へ）。 */
const INLINE_SUGGESTIONS = 3;

/** ほかの「▶」へ移るまでの間（ms）。斜めに動かして隣の行を横切っても、開いた一覧を替えない。 */
const SWITCH_DELAY = 180;

/** 一度に出す提案の数。 */
const MAX_SUGGESTIONS = 6;

/**
 * コマンドメニュー（Ctrl+Space, v3.0 §5）。キャレットの位置に出す。
 * 文字起こしの操作（話者の札・再認識・再生・分ける・校正）を先に並べ、ほかは種類ごとにまとめて「▶」で
 * 横に開く（スクロールさせない）。切り取り・コピー・貼り付けは、いちばん下の 1 行に小さく置く。
 * 打つと、中にしまったものも含めて 1 つの一覧に絞り込む。↑↓ で選び、→ で開き、Enter で実行する。
 * 一覧に無い名前を打つと、新しい話者にして割り当てる。
 */
export function CommandMenu(props: CommandMenuProps) {
  const { document, segmentIds, readOnly } = props;
  const [filter, setFilter] = useState("");
  /** ↑↓・マウスで選んだ位置（null は絞り込みに合う項目）。 */
  const [active, setActive] = useState<number | null>(null);
  const query = filter.trim().toLowerCase();
  /** 横に開いている「▶」（名前）と、その中で選んだ位置（null は、開いただけで中へは入っていない）。 */
  const [openGroup, setOpenGroup] = useState<string | null>(null);
  const [inner, setInner] = useState<number | null>(null);
  const switching = useRef(0);
  useEffect(() => () => window.clearTimeout(switching.current), []);
  const colors = useMemo(() => speakerColorIndex(document.speakers), [document.speakers]);

  const ids = new Set(segmentIds);
  const targets = document.segments.filter((s) => ids.has(s.id));
  const count = targets.length;
  const locked = targets.some((s) => s.locked);
  const noTarget = count === 0 ? tr("commandMenu.noTarget") : false;
  const editBlock = readOnly ? tr("common.isReadOnly") : noTarget;

  const items: Item[] = [];
  const noAudio = document.audio ? false : tr("common.noAudio");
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
        section: PLAIN_EDITS.has(`edit-${action}`) ? tr("common.edit") : tr("common.segment"),
        label,
        text,
        ...(hint ? { hint } : {}),
        disabled,
        run: () => onEdit(action),
      });
    const lockedBlock = editBlock || (locked ? tr("commandMenu.lockedBlock") : false);
    const unranged = props.ranged ? false : tr("commandMenu.unranged");
    edit("cut", tr("common.cut"), tr("commandMenu.cutEdit"), "Ctrl+X", lockedBlock || unranged);
    edit("copy", tr("common.copy"), tr("commandMenu.copyEdit"), "Ctrl+C", unranged);
    edit("paste", tr("common.paste"), tr("commandMenu.pasteEdit"), "Ctrl+V", lockedBlock);
    edit("selectAll", tr("common.selectAll"), tr("commandMenu.selectAllEdit"), "Ctrl+A", false);
    edit(
      "break",
      tr("commandMenu.breakEdit"),
      tr("commandMenu.breakEdit2"),
      props.keys.breakParagraph,
      lockedBlock,
    );
    edit(
      "split",
      tr("commandMenu.splitEdit"),
      tr("commandMenu.splitEdit2"),
      props.keys.splitSpeaker,
      lockedBlock || (props.ranged ? tr("commandMenu.splitEdit3") : false),
    );
  }
  items.push(...edits);
  if (onReRecognizeSelection) {
    const blocked = editBlock || noAudio || (locked ? tr("commandMenu.lockedBlock") : false);
    const chunks = new Set(targets.flatMap((s) => s.chunkIds)).size;
    const joins = count > 1 && chunks > 1;
    items.push({
      key: "recognize-as-chunk",
      section: tr("commandMenu.recognizeAsChunkSection"),
      label: tr("commandMenu.recognizeAsChunkLabel"),
      text: tr("commandMenu.recognizeAsChunkText"),
      hint: props.keys.recognizeAsChunk,
      disabled: blocked,
      run: () => onReRecognizeSelection("chunk"),
    });
    if (joins) {
      items.push({
        key: "join-chunks",
        section: tr("commandMenu.recognizeAsChunkSection"),
        label: tr("commandMenu.joinChunksLabel", { chunks }),
        text: tr("commandMenu.joinChunksText"),
        hint: props.keys.reRecognize,
        disabled: blocked,
        run: () => onReRecognizeSelection("join"),
      });
    }
    items.push({
      key: "rerecognize-selection",
      section: tr("commandMenu.recognizeAsChunkSection"),
      label: tr("commandMenu.rerecognizeSelectionLabel"),
      text: tr("commandMenu.rerecognizeSelectionText"),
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
        section: tr("commandMenu.section"),
        label: (
          <>
            「{from}」→「<b>{suggestion.replacement}</b>」
          </>
        ),
        text: tr("commandMenu.text", { from, replacement: suggestion.replacement }),
        hint: tr("commandMenu.hint"),
        disabled: readOnly ? tr("common.isReadOnly") : segment.locked ? tr("commandMenu.disabled") : false,
        run: () => props.onApplySuggestion(segment.id, suggestion.id),
        dismiss: readOnly ? undefined : () => props.onDismissSuggestion(segment.id, suggestion.id),
      });
    });
  // 話者
  for (const [index, speaker] of document.speakers.entries()) {
    const no = colors.get(speaker.id) ?? 0;
    items.push({
      key: `sp-${speaker.id}`,
      section: tr("commandMenu.section2"),
      label: speaker.name,
      text: tr("commandMenu.text2", { name: speaker.name }),
      hint: props.keys.speaker(index + 1),
      swatch: no,
      current: props.currentSpeaker === speaker.id,
      disabled: editBlock,
      run: () => props.onAssign(speaker.id),
    });
  }
  items.push({
    key: "sp-none",
    section: tr("commandMenu.section2"),
    label: tr("common.unassigned"),
    text: tr("commandMenu.spNoneText"),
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
      section: tr("commandMenu.section2"),
      label: <>{tr("commandMenu.spCreateLabelText", { typed })}</>,
      text: query,
      disabled: editBlock,
      run: () => props.onCreate(typed),
    });
  }
  items.push(
    {
      key: "rename",
      section: tr("common.speaker"),
      label: tr("commandMenu.renameLabel"),
      text: tr("commandMenu.renameText"),
      hint: props.keys.rename,
      disabled: editBlock,
      run: props.onRename,
    },
    {
      key: "manage",
      section: tr("common.speaker"),
      label: tr("commandMenu.manageLabel"),
      text: tr("commandMenu.manageText"),
      hint: props.keys.manage,
      run: props.onManageSpeakers,
    },
    {
      key: "show",
      section: tr("common.speaker"),
      label: props.showSpeakers ? tr("commandMenu.showLabel") : tr("commandMenu.showLabel2"),
      text: tr("commandMenu.showText"),
      hint: props.keys.showSpeakers,
      run: props.onToggleShowSpeakers,
    },
  );
  // 発話
  items.push(
    {
      key: "play",
      section: tr("common.segment"),
      label: props.playing ? tr("commandMenu.playLabel")
        : props.loopMode === "off"
          ? tr("commandMenu.playLabel2")
          : tr("commandMenu.playLoopLabel", { loop: LOOP_LABEL[props.loopMode] }),
      text: tr("commandMenu.playText"),
      hint: props.keys.playback,
      disabled: noAudio || noTarget,
      run: props.onTogglePlayback,
    },
    {
      key: "voiceprint",
      section: tr("common.segment"),
      label: tr("commandMenu.voiceprintLabel"),
      text: tr("commandMenu.voiceprintText"),
      hint: props.keys.voiceprint,
      disabled: props.voiceprintBlocker ?? false,
      run: props.onVoiceprint,
    },
    {
      key: "rerecognize",
      section: tr("commandMenu.recognizeSection"),
      label: count > 1 ? tr("commandMenu.rerecognizeLabel", { count }) : tr("commandMenu.rerecognizeLabel2"),
      text: tr("commandMenu.rerecognizeText"),
      hint: props.keys.reRecognizeSegments,
      disabled: editBlock || noAudio || (locked ? tr("commandMenu.lockedBlock") : false),
      run: props.onReRecognize,
    },
    {
      key: "rerecognize-chunks",
      section: tr("commandMenu.recognizeSection"),
      label: tr("commandMenu.rerecognizeChunksLabel"),
      text: tr("commandMenu.rerecognizeChunksText"),
      hint: props.keys.reRecognizeChunks,
      disabled: editBlock || noAudio || (locked ? tr("commandMenu.lockedBlock") : false),
      run: props.onReRecognizeChunks,
    },
  );
  if (props.onToggleProofread) {
    const allReviewed = count > 0 && targets.every((s) => s.reviewed);
    items.push({
      key: "proofread",
      section: tr("common.segment"),
      label: allReviewed
        ? tr("commandMenu.proofreadLabel")
        : count > 1 ? tr("commandMenu.proofreadLabel2", { count }) : tr("commandMenu.proofreadLabel3"),
      text: tr("commandMenu.proofreadText"),
      hint: props.keys.proofread,
      disabled: editBlock,
      run: props.onToggleProofread,
    });
  }
  if (props.onEditNote) {
    items.push({
      key: "note",
      section: tr("common.segment"),
      label: tr("commandMenu.noteLabel"),
      text: tr("commandMenu.noteText"),
      hint: props.keys.note,
      disabled: readOnly ? tr("common.isReadOnly") : count === 0 ? noTarget : false,
      run: props.onEditNote,
    });
  }
  if (props.onShowHistory) {
    items.push({
      key: "history",
      section: tr("common.segment"),
      label: tr("commandMenu.historyLabel"),
      text: tr("commandMenu.historyText"),
      hint: props.keys.history,
      disabled: count === 0 ? noTarget : false,
      run: props.onShowHistory,
    });
  }
  if (props.onShowAllHistory) {
    items.push({
      key: "history-all",
      section: tr("common.segment"),
      label: tr("commandMenu.historyAllLabel"),
      text: tr("commandMenu.historyAllText"),
      hint: props.keys.historyAll,
      run: props.onShowAllHistory,
    });
  }
  if (props.trim) {
    const { blocked, active, run } = props.trim;
    const trim = (action: TrimAction, label: string, disabled: string | false) =>
      items.push({
        key: action,
        section: tr("commandMenu.trimSection"),
        label,
        text: tr("commandMenu.trimText"),
        ...(props.keys[action] ? { hint: props.keys[action] } : {}),
        disabled,
        run: () => run(action),
      });
    trim("trimBefore", tr("commandMenu.trimBeforeTrim"), blocked ?? noTarget);
    trim("trimAfter", tr("commandMenu.trimAfterTrim"), blocked ?? noTarget);
    if (active) trim("cancelTrim", tr("commandMenu.cancelTrimTrim"), blocked ?? false);
  }
  items.push(
    {
      key: "copy-speakers",
      section: tr("common.segment"),
      label: count > 1 ? tr("commandMenu.copySpeakersLabel", { count }) : tr("commandMenu.copySpeakersLabel2"),
      text: tr("commandMenu.copySpeakersText"),
      hint: props.keys.copySpeakers,
      disabled: noTarget,
      run: () => props.onCopyWithSpeakers("selection"),
    },
    {
      key: "copy-all",
      section: tr("common.segment"),
      label: tr("commandMenu.copyAllLabel"),
      text: tr("commandMenu.copyAllText"),
      hint: props.keys.copyAll,
      run: () => props.onCopyWithSpeakers("all"),
    },
  );
  if (props.onExport) {
    items.push({
      key: "export",
      section: tr("common.segment"),
      label: tr("commandMenu.exportLabel"),
      text: tr("commandMenu.exportText"),
      hint: props.keys.export,
      run: props.onExport,
    });
  }
  if (locked && props.onCancelReRecognition) {
    items.push({
      key: "cancel-rerecognize",
      section: tr("commandMenu.recognizeSection"),
      label: tr("commandMenu.cancelRerecognizeLabel"),
      text: tr("commandMenu.cancelRerecognizeText"),
      hint: props.keys.cancel,
      run: props.onCancelReRecognition,
    });
  }

  // 結合は範囲を選んだときだけ出す（1 件なら先頭・末尾の Backspace / Delete）。
  if (count >= 2) {
    items.splice(items.findIndex((item) => item.key === "rerecognize"), 0, {
      key: "merge",
      section: tr("common.segment"),
      label: tr("commandMenu.mergeLabel", { count }),
      text: tr("commandMenu.mergeText"),
      hint: props.keys.merge,
      disabled:
        editBlock ||
        (areAdjacent(document.segments, ids) ? false : tr("commandMenu.mergeDisabled")),
      run: props.onMerge,
    });
  }
  items.sort((a, b) => orderOf(a.key) - orderOf(b.key));
  const shown = items.filter(
    (item) => query === "" || item.text.toLowerCase().includes(query) || item.key === "sp-create",
  );
  const suggestions = items.filter((item) => item.key.startsWith("sg-")).length;
  // 今の話者はいつも並べる。
  const moreSpeakers = new Set(
    items
      .filter((item) => item.swatch !== undefined)
      .filter((item, index) => index >= INLINE_SPEAKERS && !item.current)
      .map((item) => item.key),
  );
  const groupOf = (item: Item): string | null => {
    if (query !== "") return null;
    if (item.key.startsWith("sg-")) return suggestions > INLINE_SUGGESTIONS ? item.section : null;
    if (moreSpeakers.has(item.key)) return tr("commandMenu.moreSpeakers");
    // 文字を選んでいれば、その再認識を並べる。セグメント全体の再認識は「▶」の中へ。
    if (onReRecognizeSelection && (item.key === "rerecognize" || item.key === "rerecognize-chunks")) {
      return tr("commandMenu.moreAgain");
    }
    if (props.ranged && (item.key === "edit-break" || item.key === "edit-split")) return tr("commandMenu.moreSplit");
    return GROUP_OF[item.key] ?? null;
  };
  // 最初の一覧: そのまま出すものの後に、「▶」を項目の並びの順に置く。
  const groups = new Map<string, Item[]>();
  for (const item of shown) {
    const group = groupOf(item);
    if (group) groups.set(group, [...(groups.get(group) ?? []), item]);
  }
  const isPlainEdit = (item: Item) => query === "" && PLAIN_EDITS.has(item.key);
  const inline = shown.filter((item) => !groupOf(item));
  const top: Row[] = [
    ...inline.filter((item) => !isPlainEdit(item)).map((item): Row => ({ key: item.key, item })),
    ...[...groups].map(([name, children]): Row => ({ key: `group-${name}`, group: name, children })),
    ...inline.filter(isPlainEdit).map((item): Row => ({ key: item.key, item })),
  ];
  /** 札にして横に並べる行（話者と、どのアプリにもある編集）。 */
  const isChip = (row: Row | undefined) =>
    query === "" && row?.item !== undefined && (row.item.key.startsWith("sp-") || PLAIN_EDITS.has(row.item.key));
  const selectable = top.filter((row) => row.group !== undefined || !row.item.disabled);
  // 絞り込み中は、打った語にいちばん合う項目を最初に選ぶ（見出しの並びは変えない）。
  // 開いてすぐの Enter で話者が替わらないように、話者から始まるときは今の話者か再生を選んでおく。
  const first = selectable[0]?.item?.key.startsWith("sp-")
    ? Math.max(
        0,
        selectable.findIndex((row) => row.item?.key.startsWith("sp-") && row.item.current),
        props.currentSpeaker === "mixed" ? selectable.findIndex((row) => row.key === "play") : 0,
      )
    : 0;
  const best =
    query === "" ? first : bestMatch(selectable.flatMap((row) => (row.item ? [row.item] : [])), query);
  const activeRow = selectable[Math.min(active ?? best, Math.max(0, selectable.length - 1))];
  const openItems = (openGroup !== null && groups.get(openGroup)) || null;
  const innerItems = openItems?.filter((item) => !item.disabled) ?? [];
  const innerItem =
    openItems && inner !== null ? innerItems[Math.min(inner, innerItems.length - 1)] : undefined;
  const activeItem = innerItem ?? activeRow?.item;

  const step = (delta: number) => {
    if (innerItem) {
      const at = innerItems.indexOf(innerItem);
      setInner((at + delta + innerItems.length) % innerItems.length);
      return;
    }
    if (selectable.length === 0) return;
    setOpenGroup(null);
    const at = activeRow ? selectable.indexOf(activeRow) : 0;
    setActive((at + delta + selectable.length) % selectable.length);
  };
  /** ↑↓: 札の並びは 1 行として扱い、次の行へ移る。 */
  const leap = (delta: 1 | -1) => {
    if (innerItem || !activeRow) return step(delta);
    const line = (row: Row) => (isChip(row) ? row.item!.section : row.key);
    const total = selectable.length;
    let to = selectable.indexOf(activeRow);
    for (let n = 0; n < total && line(selectable[to]!) === line(activeRow); n += 1) to = (to + delta + total) % total;
    // 上へ移ったときも、札の並びは先頭（今の話者があればそれ）から。
    const row = selectable[to]!;
    if (isChip(row)) {
      const same = selectable.filter((other) => isChip(other) && line(other) === line(row));
      to = selectable.indexOf(same.find((other) => other.item!.current) ?? same[0]!);
    }
    setOpenGroup(null);
    setActive(to);
  };
  const close = () => {
    setOpenGroup(null);
    setInner(null);
  };
  /** キーで「▶」を開き、中の最初の項目へ移る。 */
  const enter = (group: string) => {
    window.clearTimeout(switching.current);
    setOpenGroup(group);
    setInner(0);
  };
  /** マウスを載せた行を選ぶ。「▶」なら横に開き、ほかの行なら閉じる。 */
  const hover = (row: Row) => {
    window.clearTimeout(switching.current);
    const go = () => {
      const at = selectable.indexOf(row);
      if (at >= 0) setActive(at);
      setOpenGroup(row.group ?? null);
      setInner(null);
    };
    if (openGroup !== null && openGroup !== row.group) {
      switching.current = window.setTimeout(go, SWITCH_DELAY);
    } else if (openGroup === null) go();
  };

  let lastSection = "";
  return (
    <>
      <input
        className={styles.filter}
        data-autofocus
        value={filter}
        placeholder={tr("commandMenu.placeholder")}
        aria-label={tr("commandMenu.placeholder")}
        onChange={(event) => {
          setFilter(event.target.value);
          setActive(null);
          close();
        }}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          const atEnd = event.currentTarget.selectionStart === filter.length;
          if (openItems && (event.key === "Escape" || event.key === "ArrowLeft")) {
            // 横に開いた一覧だけを閉じる。
            event.preventDefault();
            close();
          } else if (activeRow?.group !== undefined && !innerItem && atEnd && event.key === "ArrowRight") {
            event.preventDefault();
            enter(activeRow.group);
          } else if (isChip(activeRow) && !innerItem && (event.key === "ArrowLeft" || event.key === "ArrowRight")) {
            event.preventDefault();
            step(event.key === "ArrowRight" ? 1 : -1);
          } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            event.preventDefault();
            leap(event.key === "ArrowDown" ? 1 : -1);
          } else if (event.key === "Enter") {
            event.preventDefault();
            if (activeItem) activeItem.run();
            else if (activeRow?.group !== undefined) enter(activeRow.group);
          } else if (event.key === "Delete" && filter === "" && activeItem?.dismiss) {
            event.preventDefault();
            activeItem.dismiss();
          }
        }}
      />
      <div className={styles.list} role="listbox" aria-label={tr("common.actions")}>
        {top.map((row, index) => {
          if (row.group !== undefined) {
            const { group } = row;
            const opened = openItems !== null && openGroup === group;
            return (
              <div
                key={row.key}
                role="presentation"
                className={index > 0 && top[index - 1]?.item ? styles.groupStart : undefined}
              >
                <button
                  type="button"
                  role="option"
                  aria-haspopup="listbox"
                  aria-expanded={opened}
                  aria-selected={row === activeRow}
                  data-active={row === activeRow}
                  data-group={group}
                  className={styles.item}
                  // フォーカスは絞り込みの欄に残し、キーでも続けられるようにする。
                  onMouseDown={(event) => event.preventDefault()}
                  onMouseEnter={() => hover(row)}
                  onClick={() => {
                    window.clearTimeout(switching.current);
                    setActive(selectable.indexOf(row));
                    setOpenGroup(group);
                    setInner(null);
                  }}
                >
                  <span className={styles.swatchSpace} aria-hidden="true" />
                  <span className={styles.name}>{group}</span>
                  <span className={styles.arrow} aria-hidden="true">
                    ▶
                  </span>
                </button>
              </div>
            );
          }
          const { item } = row;
          if (isChip(row)) {
            // 続く札をまとめて 1 つの並びにする（2 枚目からは、先頭で描いてある）。
            const inLine = (other: Row | undefined) => isChip(other) && other!.item!.section === item.section;
            if (inLine(top[index - 1])) return null;
            const chips = top.filter(inLine);
            const speakers = item.key.startsWith("sp-");
            lastSection = item.section;
            return (
              <div key={`chips-${item.section}`} role="presentation" className={speakers ? undefined : styles.groupStart}>
                {speakers && <div className={styles.sectionTitle}>{item.section}</div>}
                <div className={styles.chips} role="group" aria-label={item.section}>
                  {chips.map((chip) => (
                    <ItemButton
                      key={chip.key}
                      item={chip.item!}
                      chip
                      active={chip === activeRow && !innerItem}
                      onHover={() => hover(chip)}
                    />
                  ))}
                </div>
              </div>
            );
          }
          const head = item.section !== lastSection ? item.section : null;
          lastSection = item.section;
          return (
            <div key={item.key} role="presentation">
              {head && <div className={styles.sectionTitle}>{head}</div>}
              <ItemButton
                item={item}
                active={row === activeRow && !innerItem}
                onHover={() => hover(row)}
              />
            </div>
          );
        })}
        {shown.length === 0 && <p className={styles.note}>{tr("commandMenu.text4")}</p>}
      </div>
      <p className={styles.footer}>{tr("commandMenu.text5")}</p>
      {openItems && openGroup !== null && (
        <Flyout
          key={openGroup}
          name={openGroup}
          onEnter={() => window.clearTimeout(switching.current)}
        >
          {openItems.map((item) => (
            <ItemButton
              key={item.key}
              item={item}
              active={item === innerItem}
              onHover={() => {
                const at = innerItems.indexOf(item);
                if (at >= 0) setInner(at);
              }}
            />
          ))}
        </Flyout>
      )}
    </>
  );
}

/** 最初の一覧の行: 項目か、横に開く「▶」。 */
type Row =
  | { key: string; item: Item; group?: undefined }
  | { key: string; group: string; children: Item[]; item?: undefined };

function ItemButton({
  item,
  active,
  chip = false,
  onHover,
}: {
  item: Item;
  active: boolean;
  /** 横に並べる小さな札。キーは説明に出す。 */
  chip?: boolean;
  onHover: () => void;
}) {
  return (
    <button
      type="button"
      role="option"
      aria-selected={active}
      aria-disabled={Boolean(item.disabled)}
      data-active={active}
      className={chip ? styles.chip : styles.item}
      data-current={item.current || undefined}
      aria-current={(chip && item.current) || undefined}
      disabled={Boolean(item.disabled)}
      title={item.disabled || (chip ? [item.label, item.current && tr("commandMenu.text3"), item.hint].filter(Boolean).join(" · ") : NOTES[item.key])}
      onMouseEnter={onHover}
      onClick={item.run}
    >
      {item.swatch !== undefined ? (
        <span
          className={styles.swatch}
          style={{ background: `var(--speaker-${item.swatch})` }}
          aria-hidden="true"
        />
      ) : (
        !chip && <span className={styles.swatchSpace} aria-hidden="true" />
      )}
      <span className={styles.name}>{item.label}</span>
      {item.current && !chip && <span className={styles.current}>{tr("commandMenu.text3")}</span>}
      {item.hint && !chip && <kbd className={styles.hint}>{item.hint}</kbd>}
    </button>
  );
}

/** 「▶」の行の横に開く一覧。右に入らなければ左へ、どちらにも入らなければ窓の中に重ねる。 */
function Flyout({ name, onEnter, children }: { name: string; onEnter: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    const menu = el?.parentElement;
    const row = menu?.querySelector(`[data-group="${CSS.escape(name)}"]`);
    if (!el || !menu || !row) return undefined;
    const fit = () => {
      const from = menu.getBoundingClientRect();
      const { offsetWidth: width, offsetHeight: height } = el;
      const right = from.right - 2;
      const left = from.left - width + 2;
      const x =
        right + width <= window.innerWidth - 8
          ? right
          : left >= 8
            ? left
            : Math.max(8, window.innerWidth - width - 8);
      const y = Math.min(row.getBoundingClientRect().top - 7, window.innerHeight - height - 8);
      el.style.left = `${x}px`;
      el.style.top = `${Math.max(8, y)}px`;
    };
    fit();
    window.addEventListener("resize", fit);
    return () => window.removeEventListener("resize", fit);
  }, [name]);
  return (
    <div
      ref={ref}
      className={styles.flyout}
      role="listbox"
      aria-label={name}
      onMouseEnter={onEnter}
    >
      {children}
    </div>
  );
}
