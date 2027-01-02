import type { KeyBinding } from "@desktop-asr/contract";
import { BOUNDARY_FINE_MS, CURSOR_FINE_MS, CURSOR_STEP_MS, RATE_STEP, VOLUME_STEP_PERCENT } from "./limits.ts";
import { getUiPrefs } from "./uiPrefs.ts";
import { tr } from "../i18n.ts";

/**
 * キーボードショートカット（リリース判定 7 / 16.34.1 / UX-11）。
 *
 * - ボタンやメニューだけの操作も含めて、利用者の操作はすべて `SHORTCUT_ACTIONS` に置く（既定のキーが
 *   無いものは空）。文字の入力・カーソルの移動・コピーなど OS 標準の操作だけを固定（`FIXED_SHORTCUTS`）にする。
 * - 操作ごとに効く場所（`ShortcutWhen`）を持つ。同時に効かない場所どうしなら、同じキーを使える。
 * - 変更はコアに `SetKeyBindings` で送り、既定から変えた操作だけを保存する。
 * - OS 標準の操作（コピー・貼り付けなど）と、文字入力を妨げるキー（修飾なしの文字）は割り当てない。
 */

export type ShortcutAction =
  | "save"
  | "undo"
  | "redo"
  | "home"
  | "loopFromCaret"
  | "playFromCaret"
  | "togglePlayback"
  | "cyclePlaybackMode"
  | "seekBack"
  | "seekForward"
  | "setLoopA"
  | "setLoopB"
  | "prevSegmentPlay"
  | "nextSegmentPlay"
  | "chunkStartEarlier"
  | "chunkStartLater"
  | "chunkEndEarlier"
  | "chunkEndLater"
  | "trimBefore"
  | "trimAfter"
  | "cancelTrim"
  | "startRecognition"
  | "recognizeAsChunk"
  | "reRecognizeSelection"
  | "renameSpeaker"
  | "commandMenu"
  | "nextReview"
  | "prevReview"
  | "focusBoundary"
  | "newChunk"
  | "findInText"
  | "findNext"
  | "findPrev"
  | "searchHistory"
  | "openSettings"
  | "shortcutList"
  | "toggleProofread"
  | "nextUnproofed"
  | "prevUnproofed"
  | "editNote"
  | "replaceInText"
  | "copyAll"
  | "slowPlayback"
  | "slower"
  | "faster"
  | "volumeUp"
  | "volumeDown"
  | "toggleTheme"
  | "focusMode"
  | "togglePanel"
  | "backToEditor"
  | "saveAs"
  | "openProject"
  | "newProject"
  | "importAudio"
  | "importVideo"
  | "importBatch"
  | "exportText"
  | "projectInfo"
  | "renameProject"
  | "openBatch"
  | "openVoiceprints"
  | "openDictionaries"
  | "breakParagraph"
  | "splitSpeaker"
  | "mergeSelection"
  | "mergeSegments"
  | "copyWithSpeakers"
  | "applySuggestion"
  | "dismissSuggestion"
  | "changeHistory"
  | "changeHistoryAll"
  | "manageSpeakers"
  | "toggleSpeakerNames"
  | "enrollVoiceprint"
  | "unassignSpeaker"
  | `assignSpeaker${SpeakerDigit}`
  | "newRecording"
  | "reserveRecording"
  | "toggleRecording"
  | "pauseRecording"
  | "openMiniWindow"
  | "stopRecognition"
  | "reRecognizeSegments"
  | "reRecognizeChunks"
  | "cancelReRecognition"
  | "stopPlayback"
  | "loopOff"
  | "loopSegment"
  | "loopRange"
  | "clearLoopPoints"
  | "replaceOne"
  | "replaceAll"
  | "zoomIn"
  | "zoomOut"
  | "zoomReset"
  | "toggleTimelineClock"
  | "bodyLarger"
  | "bodySmaller"
  | "toggleEditMode"
  | "splitAtPlayback"
  | TimelineAction
  | BoundaryAction;

/** 話者の割り当て。 */
export type SpeakerAction = "unassignSpeaker" | `assignSpeaker${SpeakerDigit}`;

/** 編集画面のほかでも効き、画面の移動や新規作成をまとめて受け持つ操作。 */
export type AppAction =
  | "home"
  | "backToEditor"
  | "openProject"
  | "newProject"
  | "newRecording"
  | "reserveRecording"
  | "importAudio"
  | "importVideo"
  | "importBatch"
  | "openBatch"
  | "openVoiceprints"
  | "openDictionaries"
  | "openSettings"
  | "toggleTheme";

export type SpeakerDigit = 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9;

/** タイムライン編集モードで、チャンクや文字の無い所を選んでいるときだけの操作。 */
export type TimelineAction =
  | "timelinePrev"
  | "timelineNext"
  | "timelinePrevFine"
  | "timelineNextFine"
  | "timelinePrevSegment"
  | "timelineNextSegment"
  | "timelinePrevChunk"
  | "timelineNextChunk"
  | "timelineFirst"
  | "timelineLast"
  | "timelineExtendPrev"
  | "timelineExtendNext"
  | "timelineExtendPrevFine"
  | "timelineExtendNextFine"
  | "timelineExtendPrevSegment"
  | "timelineExtendNextSegment"
  | "timelineExtendPrevChunk"
  | "timelineExtendNextChunk"
  | "timelineExtendPrevWhole"
  | "timelineExtendNextWhole"
  | "timelineExtendFirst"
  | "timelineExtendLast"
  | "timelineSegmentStart"
  | "timelineSegmentEnd"
  | "timelinePrevPage"
  | "timelineNextPage"
  | "timelineExtendSegmentStart"
  | "timelineExtendSegmentEnd"
  | "timelineExtendPrevPage"
  | "timelineExtendNextPage"
  | "timelinePrevGap"
  | "timelineNextGap"
  | "timelineOpen"
  | "timelineMerge"
  | "timelineClear"
  | "timelineJoinPrev";

/** 端をつかんでいるときだけの操作。 */
export type BoundaryAction =
  | "boundaryEarlier"
  | "boundaryLater"
  | "boundaryEarlierFine"
  | "boundaryLaterFine"
  | "boundaryPrev"
  | "boundaryNext"
  | "boundaryPrevChunk"
  | "boundaryNextChunk"
  | "boundaryCommit";

export type ShortcutCategory = "file" | "edit" | "speaker" | "playback" | "search" | "view";

/** 設定とキーの一覧に出す、まとまりの名前。 */
export const CATEGORY_LABEL: Record<ShortcutCategory, string> = {
  file: tr("common.file"),
  edit: tr("common.edit"),
  speaker: tr("common.speaker"),
  playback: tr("keyboardShortcuts.categoryPlayback"),
  search: tr("common.search"),
  view: tr("common.view"),
};

/**
 * 操作が効く場所。`app` はどの画面でも、`editor` は編集画面、`text` は本文、`caret` は本文で文字を
 * 選んでいないとき、`range` は選んでいるとき、`timeline` はタイムライン編集モードで区間を選んでいるとき、
 * `boundary` はその端をつかんでいるとき。
 */
export type ShortcutWhen = "app" | "editor" | "text" | "caret" | "range" | "timeline" | "boundary";

export const WHEN_LABEL: Record<ShortcutWhen, string> = {
  app: tr("keyboardShortcuts.whenLabelApp"),
  editor: tr("keyboardShortcuts.whenLabelEditor"),
  text: tr("common.body"),
  caret: tr("keyboardShortcuts.whenLabelCaret"),
  range: tr("keyboardShortcuts.whenLabelRange"),
  timeline: tr("keyboardShortcuts.whenLabelTimeline"),
  boundary: tr("keyboardShortcuts.whenLabelBoundary"),
};

/** タイムラインの中だけで効くか（文字を打つ所ではないので、文字だけのキーも割り当てられる）。 */
const onTimeline = (when: ShortcutWhen) => when === "timeline" || when === "boundary";

/**
 * `key` を割り当てた 2 つの場所の操作が、同時に効くことがあるか。
 * カーソルを動かすキー（矢印など）は、タイムラインの中ではその中の操作だけが受ける。
 */
function overlaps(a: ShortcutWhen, b: ShortcutWhen, key: string): boolean {
  const wide = (when: ShortcutWhen) => when === "app" || when === "editor";
  if (onTimeline(a) !== onTimeline(b) && EDIT_KEYS.has(norm(key).split("+").at(-1) ?? "")) return false;
  if (a === b || wide(a) || wide(b)) return true;
  return !onTimeline(a) && !onTimeline(b) && (a === "text" || b === "text");
}

export interface ShortcutDefinition {
  action: ShortcutAction;
  label: string;
  category: ShortcutCategory;
  defaults: readonly string[];
  /** 効く場所（無ければ編集画面）。 */
  when?: ShortcutWhen;
}

const SPEAKER_DIGITS: readonly SpeakerDigit[] = [1, 2, 3, 4, 5, 6, 7, 8, 9];

/** カーソルを動かす量（秒）の表示。 */
export const CURSOR_STEP = String(CURSOR_STEP_MS / 1000);
export const CURSOR_FINE = String(CURSOR_FINE_MS / 1000);

/** 「戻る」「進む」の名前。秒数は設定で変わるので、出すたびに作る。 */
export function seekLabel(action: "seekBack" | "seekForward"): string {
  const seconds = getUiPrefs().assist.seekSec;
  return action === "seekBack"
    ? tr("keyboardShortcuts.seekBackLabel", { seconds })
    : tr("keyboardShortcuts.seekForwardLabel", { seconds });
}

export const SHORTCUT_ACTIONS: readonly ShortcutDefinition[] = [
  { action: "save", label: tr("common.save"), category: "file", defaults: ["Ctrl+S"] },
  {
    action: "home",
    label: tr("keyboardShortcuts.homeLabel"),
    category: "file",
    defaults: ["Ctrl+O"],
    when: "app",
  },
  { action: "backToEditor", label: tr("common.backToEditor"), category: "file", defaults: [], when: "app" },
  { action: "saveAs", label: tr("common.saveAs"), category: "file", defaults: ["F12"] },
  { action: "openProject", label: tr("common.openProject"), category: "file", defaults: [], when: "app" },
  { action: "newProject", label: tr("keyboardShortcuts.newProjectLabel"), category: "file", defaults: [], when: "app" },
  { action: "importAudio", label: tr("keyboardShortcuts.importAudioLabel"), category: "file", defaults: [], when: "app" },
  { action: "importVideo", label: tr("keyboardShortcuts.importVideoLabel"), category: "file", defaults: [], when: "app" },
  { action: "importBatch", label: tr("keyboardShortcuts.importBatchLabel"), category: "file", defaults: [], when: "app" },
  { action: "exportText", label: tr("keyboardShortcuts.exportTextLabel"), category: "file", defaults: [] },
  { action: "renameProject", label: tr("keyboardShortcuts.renameProjectLabel"), category: "file", defaults: [] },
  { action: "projectInfo", label: tr("keyboardShortcuts.projectInfoLabel"), category: "file", defaults: [] },
  {
    action: "breakParagraph",
    label: tr("keyboardShortcuts.breakParagraphLabel"),
    category: "edit",
    defaults: ["Enter"],
    when: "text",
  },
  {
    action: "splitSpeaker",
    label: tr("keyboardShortcuts.splitSpeakerLabel"),
    category: "edit",
    defaults: ["Shift+Enter"],
    when: "caret",
  },
  {
    action: "mergeSelection",
    label: tr("keyboardShortcuts.mergeSelectionLabel"),
    category: "edit",
    defaults: ["Shift+Enter"],
    when: "range",
  },
  { action: "mergeSegments", label: tr("keyboardShortcuts.mergeSegmentsLabel"), category: "edit", defaults: [] },
  { action: "undo", label: tr("common.undo"), category: "edit", defaults: ["Ctrl+Z"] },
  {
    action: "redo",
    label: tr("common.redo"),
    category: "edit",
    defaults: ["Ctrl+Y", "Ctrl+Shift+Z"],
  },
  {
    action: "toggleEditMode",
    label: tr("keyboardShortcuts.toggleEditModeLabel"),
    category: "edit",
    defaults: ["F6", "Space+Tab"],
  },
  {
    action: "commandMenu",
    label: tr("keyboardShortcuts.commandMenuLabel"),
    category: "edit",
    defaults: ["Ctrl+Space"],
  },
  {
    action: "nextReview",
    label: tr("common.nextReview"),
    category: "edit",
    defaults: ["F8"],
  },
  {
    action: "prevReview",
    label: tr("keyboardShortcuts.prevReviewLabel"),
    category: "edit",
    defaults: ["Shift+F8"],
  },
  {
    action: "toggleProofread",
    label: tr("keyboardShortcuts.toggleProofreadLabel"),
    category: "edit",
    defaults: ["Ctrl+Enter"],
  },
  {
    action: "nextUnproofed",
    label: tr("keyboardShortcuts.nextUnproofedLabel"),
    category: "edit",
    defaults: ["Ctrl+F8"],
  },
  {
    action: "prevUnproofed",
    label: tr("keyboardShortcuts.prevUnproofedLabel"),
    category: "edit",
    defaults: ["Ctrl+Shift+F8"],
  },
  {
    action: "editNote",
    label: tr("keyboardShortcuts.editNoteLabel"),
    category: "edit",
    defaults: ["Alt+N", "Space+N"],
  },
  {
    action: "copyAll",
    label: tr("keyboardShortcuts.copyAllLabel"),
    category: "edit",
    defaults: ["Ctrl+Shift+C"],
  },
  { action: "copyWithSpeakers", label: tr("keyboardShortcuts.copyWithSpeakersLabel"), category: "edit", defaults: [] },
  { action: "applySuggestion", label: tr("keyboardShortcuts.applySuggestionLabel"), category: "edit", defaults: [] },
  { action: "dismissSuggestion", label: tr("keyboardShortcuts.dismissSuggestionLabel"), category: "edit", defaults: [] },
  { action: "changeHistory", label: tr("keyboardShortcuts.changeHistoryLabel"), category: "edit", defaults: [] },
  { action: "changeHistoryAll", label: tr("keyboardShortcuts.changeHistoryAllLabel"), category: "edit", defaults: [] },
  {
    action: "renameSpeaker",
    label: tr("keyboardShortcuts.renameSpeakerLabel"),
    category: "speaker",
    defaults: ["F2"],
  },
  ...SPEAKER_DIGITS.map(
    (n): ShortcutDefinition => ({
      action: `assignSpeaker${n}`,
      label: tr("keyboardShortcuts.shortcutActionsLabel", { n }),
      category: "speaker",
      defaults: [`Alt+${n}`, `Space+${n}`],
    }),
  ),
  { action: "unassignSpeaker", label: tr("keyboardShortcuts.unassignSpeakerLabel"), category: "speaker", defaults: ["Alt+0", "Space+0"] },
  { action: "manageSpeakers", label: tr("keyboardShortcuts.manageSpeakersLabel"), category: "speaker", defaults: [] },
  { action: "toggleSpeakerNames", label: tr("keyboardShortcuts.toggleSpeakerNamesLabel"), category: "speaker", defaults: [] },
  { action: "enrollVoiceprint", label: tr("keyboardShortcuts.enrollVoiceprintLabel"), category: "speaker", defaults: [] },
  { action: "openVoiceprints", label: tr("keyboardShortcuts.openVoiceprintsLabel"), category: "speaker", defaults: [], when: "app" },
  {
    action: "loopFromCaret",
    label: tr("keyboardShortcuts.loopFromCaretLabel"),
    category: "playback",
    defaults: ["Space"],
  },
  {
    action: "playFromCaret",
    label: tr("keyboardShortcuts.playFromCaretLabel"),
    category: "playback",
    defaults: ["Space+Enter"],
  },
  {
    action: "togglePlayback",
    label: tr("keyboardShortcuts.togglePlaybackLabel"),
    category: "playback",
    defaults: ["Space+P", "Alt+P"],
  },
  {
    action: "cyclePlaybackMode",
    label: tr("keyboardShortcuts.cyclePlaybackModeLabel"),
    category: "playback",
    defaults: ["Space+L", "Alt+L"],
  },
  {
    action: "seekBack",
    get label() {
      return seekLabel("seekBack");
    },
    category: "playback",
    defaults: ["Space+←", "Ctrl+["],
  },
  {
    action: "seekForward",
    get label() {
      return seekLabel("seekForward");
    },
    category: "playback",
    defaults: ["Space+→", "Ctrl+]"],
  },
  {
    action: "setLoopA",
    label: tr("keyboardShortcuts.setLoopALabel"),
    category: "playback",
    defaults: ["Space+[", "Alt+["],
  },
  {
    action: "setLoopB",
    label: tr("keyboardShortcuts.setLoopBLabel"),
    category: "playback",
    defaults: ["Space+]", "Alt+]"],
  },
  {
    action: "prevSegmentPlay",
    label: tr("keyboardShortcuts.prevSegmentPlayLabel"),
    category: "playback",
    defaults: ["Alt+↑"],
  },
  {
    action: "nextSegmentPlay",
    label: tr("keyboardShortcuts.nextSegmentPlayLabel"),
    category: "playback",
    defaults: ["Alt+↓"],
  },
  {
    action: "chunkStartEarlier",
    label: tr("keyboardShortcuts.chunkStartEarlierLabel"),
    category: "playback",
    defaults: ["Shift+Space+↑"],
  },
  {
    action: "chunkStartLater",
    label: tr("keyboardShortcuts.chunkStartLaterLabel"),
    category: "playback",
    defaults: ["Shift+Space+↓"],
  },
  {
    action: "chunkEndEarlier",
    label: tr("keyboardShortcuts.chunkEndEarlierLabel"),
    category: "playback",
    defaults: ["Space+↑"],
  },
  {
    action: "chunkEndLater",
    label: tr("keyboardShortcuts.chunkEndLaterLabel"),
    category: "playback",
    defaults: ["Space+↓"],
  },
  {
    action: "slowPlayback",
    label: tr("keyboardShortcuts.slowPlaybackLabel"),
    category: "playback",
    defaults: ["Space+/", "Ctrl+Shift+Space"],
  },
  {
    action: "slower",
    label: tr("keyboardShortcuts.slowerLabel", { step: RATE_STEP }),
    category: "playback",
    defaults: ["Space+,"],
  },
  {
    action: "faster",
    label: tr("keyboardShortcuts.fasterLabel", { step: RATE_STEP }),
    category: "playback",
    defaults: ["Space+."],
  },
  {
    action: "volumeUp",
    label: tr("keyboardShortcuts.volumeUpLabel", { step: VOLUME_STEP_PERCENT }),
    category: "playback",
    defaults: ["Space+PageUp"],
  },
  {
    action: "volumeDown",
    label: tr("keyboardShortcuts.volumeDownLabel", { step: VOLUME_STEP_PERCENT }),
    category: "playback",
    defaults: ["Space+PageDown"],
  },
  {
    action: "focusBoundary",
    label: tr("keyboardShortcuts.focusBoundaryLabel"),
    category: "playback",
    defaults: ["Alt+B", "Space+B"],
  },
  {
    action: "newChunk",
    label: tr("keyboardShortcuts.newChunkLabel"),
    category: "playback",
    defaults: ["Alt+C", "Space+C"],
  },
  {
    action: "recognizeAsChunk",
    label: tr("keyboardShortcuts.recognizeAsChunkLabel"),
    category: "playback",
    defaults: ["Alt+R", "Space+R"],
  },
  {
    action: "splitAtPlayback",
    label: tr("keyboardShortcuts.splitAtPlaybackLabel"),
    category: "playback",
    defaults: ["Space+S"],
  },
  {
    action: "reRecognizeSelection",
    label: tr("keyboardShortcuts.reRecognizeSelectionLabel"),
    category: "playback",
    defaults: [],
  },
  {
    action: "startRecognition",
    label: tr("keyboardShortcuts.startRecognitionLabel"),
    category: "playback",
    defaults: ["Ctrl+Shift+R"],
  },
  { action: "stopRecognition", label: tr("keyboardShortcuts.stopRecognitionLabel"), category: "playback", defaults: [] },
  { action: "reRecognizeSegments", label: tr("keyboardShortcuts.reRecognizeSegmentsLabel"), category: "playback", defaults: [] },
  {
    action: "reRecognizeChunks",
    label: tr("keyboardShortcuts.reRecognizeChunksLabel"),
    category: "playback",
    defaults: [],
  },
  { action: "trimBefore", label: tr("keyboardShortcuts.trimBeforeLabel"), category: "playback", defaults: [] },
  { action: "trimAfter", label: tr("keyboardShortcuts.trimAfterLabel"), category: "playback", defaults: [] },
  { action: "cancelTrim", label: tr("keyboardShortcuts.cancelTrimLabel"), category: "playback", defaults: [] },
  { action: "cancelReRecognition", label: tr("keyboardShortcuts.cancelReRecognitionLabel"), category: "playback", defaults: [] },
  { action: "newRecording", label: tr("keyboardShortcuts.newRecordingLabel"), category: "playback", defaults: [], when: "app" },
  { action: "reserveRecording", label: tr("common.reserveRecording"), category: "playback", defaults: [], when: "app" },
  { action: "toggleRecording", label: tr("keyboardShortcuts.toggleRecordingLabel"), category: "playback", defaults: [] },
  { action: "pauseRecording", label: tr("keyboardShortcuts.pauseRecordingLabel"), category: "playback", defaults: [] },
  { action: "openMiniWindow", label: tr("keyboardShortcuts.openMiniWindowLabel"), category: "playback", defaults: [] },
  { action: "stopPlayback", label: tr("keyboardShortcuts.stopPlaybackLabel"), category: "playback", defaults: [] },
  { action: "loopOff", label: tr("keyboardShortcuts.loopOffLabel"), category: "playback", defaults: [] },
  { action: "loopSegment", label: tr("keyboardShortcuts.loopSegmentLabel"), category: "playback", defaults: [] },
  { action: "loopRange", label: tr("keyboardShortcuts.loopRangeLabel"), category: "playback", defaults: [] },
  { action: "clearLoopPoints", label: tr("keyboardShortcuts.clearLoopPointsLabel"), category: "playback", defaults: [] },
  ...(
    [
      ["timelinePrev", tr("keyboardShortcuts.timelinePrevLabel", { s: CURSOR_STEP }), ["↑"]],
      ["timelineNext", tr("keyboardShortcuts.timelineNextLabel", { s: CURSOR_STEP }), ["↓"]],
      ["timelinePrevFine", tr("keyboardShortcuts.timelinePrevFineLabel", { s: CURSOR_FINE }), ["Ctrl+↑"]],
      ["timelineNextFine", tr("keyboardShortcuts.timelineNextFineLabel", { s: CURSOR_FINE }), ["Ctrl+↓"]],
      ["timelinePrevSegment", tr("keyboardShortcuts.timelinePrevSegmentLabel"), ["Alt+↑"]],
      ["timelineNextSegment", tr("keyboardShortcuts.timelineNextSegmentLabel"), ["Alt+↓"]],
      ["timelinePrevChunk", tr("keyboardShortcuts.timelinePrevChunkLabel"), ["←"]],
      ["timelineNextChunk", tr("keyboardShortcuts.timelineNextChunkLabel"), ["→"]],
      ["timelineFirst", tr("keyboardShortcuts.timelineFirstLabel"), ["Ctrl+Home"]],
      ["timelineLast", tr("keyboardShortcuts.timelineLastLabel"), ["Ctrl+End"]],
      ["timelineExtendPrev", tr("keyboardShortcuts.timelineExtendPrevLabel", { s: CURSOR_STEP }), ["Shift+↑"]],
      ["timelineExtendNext", tr("keyboardShortcuts.timelineExtendNextLabel", { s: CURSOR_STEP }), ["Shift+↓"]],
      ["timelineExtendPrevFine", tr("keyboardShortcuts.timelineExtendPrevFineLabel", { s: CURSOR_FINE }), ["Ctrl+Shift+↑"]],
      ["timelineExtendNextFine", tr("keyboardShortcuts.timelineExtendNextFineLabel", { s: CURSOR_FINE }), ["Ctrl+Shift+↓"]],
      ["timelineExtendPrevSegment", tr("keyboardShortcuts.timelineExtendPrevSegmentLabel"), ["Alt+Shift+↑"]],
      ["timelineExtendNextSegment", tr("keyboardShortcuts.timelineExtendNextSegmentLabel"), ["Alt+Shift+↓"]],
      ["timelineExtendPrevChunk", tr("keyboardShortcuts.timelineExtendPrevChunkLabel"), ["Shift+←"]],
      ["timelineExtendNextChunk", tr("keyboardShortcuts.timelineExtendNextChunkLabel"), ["Shift+→"]],
      ["timelineExtendPrevWhole", tr("keyboardShortcuts.timelineExtendPrevWholeLabel"), ["Ctrl+Shift+←"]],
      ["timelineExtendNextWhole", tr("keyboardShortcuts.timelineExtendNextWholeLabel"), ["Ctrl+Shift+→"]],
      ["timelineExtendFirst", tr("keyboardShortcuts.timelineExtendFirstLabel"), ["Ctrl+Shift+Home"]],
      ["timelineExtendLast", tr("keyboardShortcuts.timelineExtendLastLabel"), ["Ctrl+Shift+End"]],
      ["timelineSegmentStart", tr("keyboardShortcuts.timelineSegmentStartLabel"), ["Home"]],
      ["timelineSegmentEnd", tr("keyboardShortcuts.timelineSegmentEndLabel"), ["End"]],
      ["timelinePrevPage", tr("keyboardShortcuts.timelinePrevPageLabel"), ["PageUp"]],
      ["timelineNextPage", tr("keyboardShortcuts.timelineNextPageLabel"), ["PageDown"]],
      ["timelineExtendSegmentStart", tr("keyboardShortcuts.timelineExtendSegmentStartLabel"), ["Shift+Home"]],
      ["timelineExtendSegmentEnd", tr("keyboardShortcuts.timelineExtendSegmentEndLabel"), ["Shift+End"]],
      ["timelineExtendPrevPage", tr("keyboardShortcuts.timelineExtendPrevPageLabel"), ["Shift+PageUp"]],
      ["timelineExtendNextPage", tr("keyboardShortcuts.timelineExtendNextPageLabel"), ["Shift+PageDown"]],
      ["timelinePrevGap", tr("keyboardShortcuts.timelinePrevGapLabel"), ["Shift+Tab"]],
      ["timelineNextGap", tr("keyboardShortcuts.timelineNextGapLabel"), ["Tab"]],
      ["timelineOpen", tr("keyboardShortcuts.timelineOpenLabel"), ["Enter"]],
      ["timelineMerge", tr("keyboardShortcuts.timelineMergeLabel"), ["Shift+Enter"]],
      ["timelineClear", tr("keyboardShortcuts.timelineClearLabel"), ["Delete"]],
      ["timelineJoinPrev", tr("keyboardShortcuts.timelineJoinPrevLabel"), ["Backspace"]],
    ] as const
  ).map(
    ([action, label, defaults]): ShortcutDefinition => ({
      action,
      label,
      category: "playback",
      defaults,
      when: "timeline",
    }),
  ),
  ...(
    [
      ["boundaryEarlier", tr("keyboardShortcuts.boundaryEarlierShortcutActions"), ["↑"]],
      ["boundaryLater", tr("keyboardShortcuts.boundaryLaterShortcutActions"), ["↓"]],
      ["boundaryEarlierFine", tr("keyboardShortcuts.boundaryEarlierFineShortcutActions", { ms: BOUNDARY_FINE_MS }), ["Ctrl+↑", "Shift+↑"]],
      ["boundaryLaterFine", tr("keyboardShortcuts.boundaryLaterFineShortcutActions", { ms: BOUNDARY_FINE_MS }), ["Ctrl+↓", "Shift+↓"]],
      ["boundaryPrev", tr("keyboardShortcuts.boundaryPrevShortcutActions"), ["Shift+Tab"]],
      ["boundaryNext", tr("keyboardShortcuts.boundaryNextShortcutActions"), ["Tab"]],
      ["boundaryPrevChunk", tr("keyboardShortcuts.boundaryPrevChunkShortcutActions"), ["Shift+←"]],
      ["boundaryNextChunk", tr("keyboardShortcuts.boundaryNextChunkShortcutActions"), ["Shift+→"]],
      ["boundaryCommit", tr("keyboardShortcuts.boundaryCommitShortcutActions"), ["Enter"]],
    ] as const
  ).map(
    ([action, label, defaults]): ShortcutDefinition => ({
      action,
      label,
      category: "playback",
      defaults,
      when: "boundary",
    }),
  ),
  {
    action: "findInText",
    label: tr("common.findInText"),
    category: "search",
    defaults: ["Ctrl+F"],
  },
  {
    action: "replaceInText",
    label: tr("keyboardShortcuts.replaceInTextLabel"),
    category: "search",
    defaults: ["Ctrl+H"],
  },
  { action: "findNext", label: tr("keyboardShortcuts.findNextLabel"), category: "search", defaults: ["F3"] },
  {
    action: "findPrev",
    label: tr("keyboardShortcuts.findPrevLabel"),
    category: "search",
    defaults: ["Shift+F3"],
  },
  {
    action: "searchHistory",
    label: tr("keyboardShortcuts.searchHistoryLabel"),
    category: "search",
    defaults: ["Ctrl+Shift+F"],
  },
  { action: "replaceOne", label: tr("keyboardShortcuts.replaceOneLabel"), category: "search", defaults: [] },
  { action: "replaceAll", label: tr("keyboardShortcuts.replaceAllLabel"), category: "search", defaults: [] },
  {
    action: "openSettings",
    label: tr("common.settings"),
    category: "view",
    defaults: ["Ctrl+,"],
    when: "app",
  },
  {
    action: "shortcutList",
    label: tr("keyboardShortcuts.shortcutListLabel"),
    category: "view",
    defaults: ["Ctrl+/", "F1"],
  },
  {
    action: "toggleTheme",
    label: tr("keyboardShortcuts.toggleThemeLabel"),
    category: "view",
    defaults: ["Ctrl+Shift+L"],
    when: "app",
  },
  {
    action: "focusMode",
    label: tr("keyboardShortcuts.focusModeLabel"),
    category: "view",
    defaults: ["Ctrl+Shift+M", "F11"],
  },
  {
    action: "togglePanel",
    label: tr("keyboardShortcuts.togglePanelLabel"),
    category: "view",
    defaults: ["Ctrl+B"],
  },
  {
    action: "zoomIn",
    label: tr("keyboardShortcuts.zoomInLabel"),
    category: "view",
    defaults: ["Ctrl+=", "Ctrl+;", "Ctrl++", "Ctrl+Shift++"],
  },
  { action: "zoomOut", label: tr("keyboardShortcuts.zoomOutLabel"), category: "view", defaults: ["Ctrl+-"] },
  { action: "zoomReset", label: tr("keyboardShortcuts.zoomResetLabel"), category: "view", defaults: ["Ctrl+0"] },
  { action: "toggleTimelineClock", label: tr("keyboardShortcuts.toggleTimelineClockLabel"), category: "view", defaults: [] },
  { action: "bodyLarger", label: tr("keyboardShortcuts.bodyLargerLabel"), category: "view", defaults: [] },
  { action: "bodySmaller", label: tr("keyboardShortcuts.bodySmallerLabel"), category: "view", defaults: [] },
  { action: "openDictionaries", label: tr("keyboardShortcuts.openDictionariesLabel"), category: "view", defaults: [], when: "app" },
  { action: "openBatch", label: tr("keyboardShortcuts.openBatchLabel"), category: "view", defaults: [], when: "app" },
];

/** 変更できないキー（文字の入力・カーソルの移動・OS 標準の操作）。 */
export const FIXED_SHORTCUTS: readonly {
  keys: string;
  label: string;
  /** 何が起きるか・いつ使えるか。 */
  note: string;
  category: ShortcutCategory;
}[] = [
  { keys: "↑↓←→ / Home / End / PageUp / PageDown", label: tr("keyboardShortcuts.fixedShortcutsLabel"), note: tr("shortcutNotes.fixedMove"), category: "edit" },
  { keys: "Ctrl+C / Ctrl+X / Ctrl+V", label: tr("keyboardShortcuts.fixedShortcutsLabel2"), note: tr("shortcutNotes.fixedClipboard"), category: "edit" },
  { keys: tr("keyboardShortcuts.fixedShortcutsKeys"), label: tr("keyboardShortcuts.fixedShortcutsLabel3"), note: tr("shortcutNotes.fixedSelectAll"), category: "edit" },
  { keys: tr("keyboardShortcuts.fixedShortcutsKeys2"), label: tr("keyboardShortcuts.fixedShortcutsLabel4"), note: tr("shortcutNotes.fixedBlank"), category: "edit" },
  {
    keys: tr("keyboardShortcuts.fixedShortcutsKeys3"),
    label: tr("keyboardShortcuts.fixedShortcutsLabel5"),
    note: tr("shortcutNotes.fixedJoin"),
    category: "edit",
  },
  {
    keys: "Esc",
    label: tr("keyboardShortcuts.fixedShortcutsLabel6"),
    note: tr("shortcutNotes.fixedEscape"),
    category: "edit",
  },
  {
    keys: tr("keyboardShortcuts.fixedShortcutsKeys4"),
    label: tr("keyboardShortcuts.fixedShortcutsLabel7"),
    note: tr("shortcutNotes.fixedName"),
    category: "speaker",
  },
  {
    keys: tr("keyboardShortcuts.fixedShortcutsKeys5"),
    label: tr("keyboardShortcuts.fixedShortcutsLabel8"),
    note: tr("shortcutNotes.fixedFind"),
    category: "search",
  },
  { keys: "Tab", label: tr("keyboardShortcuts.fixedShortcutsLabel9"), note: tr("shortcutNotes.fixedTab"), category: "view" },
  { keys: tr("keyboardShortcuts.fixedShortcutsKeys6"), label: tr("keyboardShortcuts.fixedShortcutsLabel10"), note: tr("shortcutNotes.fixedWheel"), category: "view" },
];

/** OS・ブラウザの標準操作として残すキー。 */
const RESERVED: Record<string, string> = {
  "ctrl+c": tr("common.copy"),
  "ctrl+v": tr("common.paste"),
  "ctrl+x": tr("common.cut"),
  "ctrl+a": tr("common.selectAll"),
  "ctrl+p": tr("keyboardShortcuts.reservedKctrlp"),
  "ctrl+w": tr("keyboardShortcuts.reservedKctrlw"),
  "ctrl+q": tr("common.exit"),
  "alt+f4": tr("keyboardShortcuts.reservedKctrlw"),
  "alt+tab": tr("keyboardShortcuts.reservedKalttab"),
  enter: tr("keyboardShortcuts.reservedEnter"),
  escape: tr("keyboardShortcuts.reservedEscape"),
  tab: tr("keyboardShortcuts.fixedShortcutsLabel9"),
  "shift+tab": tr("keyboardShortcuts.fixedShortcutsLabel9"),
  "shift+space": tr("keyboardShortcuts.reservedKshiftspace"),
  "ctrl+insert": tr("common.copy"),
  "shift+insert": tr("common.paste"),
  "shift+delete": tr("common.cut"),
};

/** 文字の編集とカーソルの移動に使うキー。Ctrl・Alt と組み合わせないと、操作には割り当てられない。 */
const EDIT_KEYS = new Set([
  "↑", "↓", "←", "→", "home", "end", "pageup", "pagedown", "backspace", "delete", "insert", "enter",
]);
/** Ctrl（と Shift）と組み合わせても、カーソルの移動・語の削除に使うキー。 */
const CTRL_EDIT_KEYS = new Set(["←", "→", "home", "end", "backspace", "delete"]);

export type Bindings = Record<ShortcutAction, string[]>;

type KeyEventLike = Pick<
  KeyboardEvent,
  "key" | "ctrlKey" | "metaKey" | "shiftKey" | "altKey"
> & { code?: string };

const KEY_NAMES: Record<string, string> = {
  " ": "Space",
  arrowup: "↑",
  arrowdown: "↓",
  arrowleft: "←",
  arrowright: "→",
  escape: "Escape",
  enter: "Enter",
  tab: "Tab",
  backspace: "Backspace",
  delete: "Delete",
  home: "Home",
  end: "End",
  pageup: "PageUp",
  pagedown: "PageDown",
};

/** Tab を押した。Linux の WebKit では、Shift+Tab の key が "Unidentified" になる。 */
export const isTab = (event: Pick<KeyEventLike, "key" | "code">) =>
  event.key === "Tab" || (event.key === "Unidentified" && event.code === "Tab");

/** キー操作の表記（`Ctrl+Shift+R` など）。修飾キーだけのときは `null`。Mac の ⌘ は Ctrl と同じ扱い。 */
export function comboFromEvent(event: KeyEventLike): string | null {
  const raw = isTab(event) ? "Tab" : event.key;
  if (
    [
      "Control",
      "Shift",
      "Alt",
      "Meta",
      "OS",
      "Process",
      "Dead",
      "Unidentified",
    ].includes(raw)
  ) {
    return null;
  }
  // Alt+文字は配列や OS で別の文字になる（Mac の Option など）ので、物理キーで読む。
  const physical =
    event.altKey && event.code
      ? /^Key([A-Z])$/.exec(event.code)?.[1] ??
        /^Digit([0-9])$/.exec(event.code)?.[1]
      : undefined;
  const lower = raw.toLowerCase();
  const name =
    physical ??
    KEY_NAMES[lower] ??
    (raw.length === 1 ? raw.toUpperCase() : raw);
  const parts: string[] = [];
  if (event.ctrlKey || event.metaKey) parts.push("Ctrl");
  if (event.altKey) parts.push("Alt");
  if (event.shiftKey) parts.push("Shift");
  parts.push(name);
  return parts.join("+");
}

const norm = (combo: string) => combo.trim().toLowerCase();

const DEFINITIONS = new Map(SHORTCUT_ACTIONS.map((def) => [def.action, def] as const));

/** 操作が効く場所。 */
export function whenOf(action: ShortcutAction): ShortcutWhen {
  return DEFINITIONS.get(action)?.when ?? "editor";
}

/**
 * 既定に、保存した変更を重ねる。知らない操作の変更は無視する。
 * 後から増えた操作の既定のキーを、利用者が別の操作に割り当てていれば、利用者の割り当てを残す。
 */
export function resolveBindings(
  overrides: readonly KeyBinding[] = [],
): Bindings {
  const out = {} as Bindings;
  for (const def of SHORTCUT_ACTIONS) out[def.action] = [...def.defaults];
  for (const o of overrides) {
    if (o.action in out) out[o.action as ShortcutAction] = [...o.keys];
  }
  // 取り込んだファイルに固定のキー（コピー・文字の入力など）があっても、割り当てない。
  for (const o of overrides) {
    if (!(o.action in out)) continue;
    const action = o.action as ShortcutAction;
    out[action] = out[action].filter((key) => {
      const problem = bindingProblem(out, action, key);
      return !problem || Boolean(problem.taken);
    });
  }
  const changed = new Set(overrides.map((o) => o.action));
  for (const def of SHORTCUT_ACTIONS) {
    if (changed.size === 0) break;
    if (changed.has(def.action)) continue;
    out[def.action] = out[def.action].filter(
      (key) => !bindingProblem(out, def.action, key)?.taken?.some((other) => changed.has(other)),
    );
  }
  return out;
}

/** 既定と違う操作だけを、保存する形にする。 */
export function overridesFrom(bindings: Bindings): KeyBinding[] {
  return SHORTCUT_ACTIONS.filter(
    (def) =>
      bindings[def.action].length !== def.defaults.length ||
      bindings[def.action].some(
        (k, i) => norm(k) !== norm(def.defaults[i] ?? ""),
      ),
  ).map((def) => ({ action: def.action, keys: [...bindings[def.action]] }));
}

/** キーを割り当てられない理由。`taken` は、そのキーを使っている操作（付け替えればよい）。 */
export interface BindingProblem {
  message: string;
  taken?: ShortcutAction[];
}

/**
 * キーを `action` に割り当てられない理由（無ければ `null`）。OS 標準・文字入力・他の操作との競合を見る。
 */
export function bindingProblem(
  bindings: Bindings,
  action: ShortcutAction,
  combo: string,
): BindingProblem | null {
  const key = norm(combo);
  const when = whenOf(action);
  const inText = when === "text" || when === "caret" || when === "range";
  const usual = DEFINITIONS.get(action)?.defaults.some((k) => norm(k) === key) ?? false;
  const reserved = RESERVED[key];
  // 改段落・端の確定は Enter を使える。既定のキーには、いつでも戻せる。
  if (reserved && !usual && !(key === "enter" && (inText || onTimeline(when)))) {
    return { message: tr("keyboardShortcuts.bindingProblemMessage", { combo, reserved }) };
  }
  const parts = key.endsWith("++") ? [...key.slice(0, -2).split("+"), "+"] : key.split("+");
  const space = /^(shift\+)?space(\+|$)/.test(key);
  if (space && (inText || onTimeline(when))) {
    return { message: tr("keyboardShortcuts.bindingProblemMessage2") };
  }
  const ctrl = parts.includes("ctrl");
  const base = parts[parts.length - 1] ?? "";
  if (!usual && !onTimeline(when) && !space && !parts.includes("alt")) {
    if (EDIT_KEYS.has(base) && !(inText && base === "enter") && (!ctrl || CTRL_EDIT_KEYS.has(base))) {
      return { message: tr("keyboardShortcuts.bindingProblemMessage3", { combo }) };
    }
    if (!ctrl && base.length === 1) {
      return {
        message: tr("keyboardShortcuts.bindingProblemMessage4", { combo }),
      };
    }
  }
  const taken = SHORTCUT_ACTIONS.filter(
    (def) =>
      def.action !== action &&
      overlaps(when, def.when ?? "editor", key) &&
      bindings[def.action].some((k) => norm(k) === key),
  );
  if (taken.length === 0) return null;
  return {
    message: tr("keyboardShortcuts.bindingProblemMessage5", { combo, list: taken.map((def) => tr("common.quoted", { text: def.label })).join("") }),
    taken: taken.map((def) => def.action),
  };
}

/** `combo` を `action` に割り当てる。`add` なら足し、そうでなければ置き換える。`taken` からは外す。 */
export function assignKey(
  bindings: Bindings,
  action: ShortcutAction,
  combo: string,
  add: boolean,
  taken: readonly ShortcutAction[] = [],
): Bindings {
  const key = norm(combo);
  const next = { ...bindings };
  for (const other of taken) next[other] = next[other].filter((k) => norm(k) !== key);
  const current = add ? bindings[action].filter((k) => norm(k) !== key) : [];
  next[action] = [...current, combo];
  return next;
}

/** 保存した割り当てで、同時に効く別の操作と重なっているキー。 */
export function clashingKeys(bindings: Bindings, action: ShortcutAction): string[] {
  return bindings[action].filter((key) => bindingProblem(bindings, action, key)?.taken);
}

/**
 * グローバルな操作。Space / ペイン固有キーの抑止は呼び出し側で行う。
 * 16.22.5: 本文入力中は文字入力を妨げない。
 */
export function shortcutActionFromEvent(
  event: KeyEventLike,
  bindings: Bindings = resolveBindings(),
  places: readonly ShortcutWhen[] = ANYWHERE,
): ShortcutAction | "none" {
  return shortcutActionOf(comboFromEvent(event), bindings, places);
}

/** 話者の割り当ての番号（1〜9、0 は未割当）。それ以外の操作なら null。 */
export function speakerNumber(action: SpeakerAction): number;
export function speakerNumber(action: ShortcutAction): number | null;
export function speakerNumber(action: ShortcutAction): number | null {
  if (action === "unassignSpeaker") return 0;
  const digit = /^assignSpeaker([1-9])$/.exec(action)?.[1];
  return digit === undefined ? null : Number(digit);
}

/** `no` 番目の話者（0 は未割当）を割り当てるキー。無ければ undefined。 */
export function speakerKey(bindings: Bindings, no: number): string | undefined {
  if (no === 0) return bindings.unassignSpeaker[0];
  return SPEAKER_DIGITS.includes(no as SpeakerDigit)
    ? bindings[`assignSpeaker${no as SpeakerDigit}`][0]
    : undefined;
}

/** 話者の割り当てのキーをまとめた表記（既定なら `Alt+1〜9 / Alt+0`）。無ければ空。 */
export function speakerKeysLabel(bindings: Bindings): string {
  const usual = SPEAKER_DIGITS.every((n) => norm(speakerKey(bindings, n) ?? "") === `alt+${n}`);
  const keys = usual ? ["Alt+1〜9"] : SPEAKER_DIGITS.map((n) => speakerKey(bindings, n));
  return [...keys, speakerKey(bindings, 0)].filter(Boolean).join(" / ");
}

/** 編集画面のどこでも効く場所。 */
const ANYWHERE: readonly ShortcutWhen[] = ["app", "editor"];
/** キーから操作を引く表（割り当てが変わるまで使い回す）。 */
const tables = new WeakMap<Bindings, Map<string, ShortcutDefinition[]>>();

function tableOf(bindings: Bindings): Map<string, ShortcutDefinition[]> {
  let table = tables.get(bindings);
  if (!table) {
    table = new Map();
    for (const def of SHORTCUT_ACTIONS) {
      for (const key of bindings[def.action]) {
        const at = norm(key);
        table.set(at, [...(table.get(at) ?? []), def]);
      }
    }
    tables.set(bindings, table);
  }
  return table;
}

/** キーの表記（`Ctrl+S`・`Space+L` など）に割り当てた、その場所で効く操作。 */
export function shortcutActionOf(
  combo: string | null,
  bindings: Bindings,
  places: readonly ShortcutWhen[] = ANYWHERE,
): ShortcutAction | "none" {
  if (!combo) return "none";
  const found = tableOf(bindings).get(norm(combo));
  return found?.find((def) => places.includes(def.when ?? "editor"))?.action ?? "none";
}

/** 操作の表示用のキー（無ければ「なし」）。 */
export function keysLabel(bindings: Bindings, action: ShortcutAction): string {
  const keys = bindings[action];
  return keys.length === 0 ? tr("common.none") : keys.join(" / ");
}

/** 入力欄・編集中はグローバル Space 等を抑止する。 */
export function isTypingTarget(target: EventTarget | null): boolean {
  if (!target || typeof target !== "object") return false;
  const el = target as {
    tagName?: string;
    isContentEditable?: boolean;
  };
  const tag = el.tagName;
  return (
    tag === "INPUT" ||
    tag === "TEXTAREA" ||
    tag === "SELECT" ||
    Boolean(el.isContentEditable)
  );
}

/**
 * 本文（発話）の上で、未確定の入力が無い。
 * このときの Ctrl+Z / Ctrl+Y はブラウザ標準の取り消しではなく文書の履歴に渡す。
 */
export function isCleanSegmentTarget(target: EventTarget | null): boolean {
  const el = target as { closest?: (s: string) => Element | null } | null;
  if (!el || typeof el.closest !== "function") return false;
  const segment = el.closest("[data-segment]");
  return Boolean(segment && !segment.hasAttribute("data-dirty"));
}

/** 本文で打った文字を、ブラウザの取り消しで戻した直後か（SegmentText が付ける印）。 */
export function isRedoableTarget(target: EventTarget | null): boolean {
  const el = target as { closest?: (s: string) => Element | null } | null;
  return Boolean(el?.closest?.("[data-redoable]"));
}

const BROWSER_KEYS = new Set([
  "f1", "f6", "f11", "f12", "f5", "ctrl+f5", "shift+f5", "ctrl+r", "ctrl+shift+r", "ctrl+f", "f3", "shift+f3", "ctrl+g",
  "ctrl+shift+g", "ctrl+p", "ctrl+u", "ctrl+j", "f7", "alt+←", "alt+→",
  "ctrl+=", "ctrl+;", "ctrl++", "ctrl+shift++", "ctrl+-", "ctrl+0",
]);

/** ブラウザの部品が自分の機能に使うキー（読み込み直し・印刷・ページ内検索など）。アプリでは止める。 */
export function isBrowserKey(event: KeyEventLike): boolean {
  const combo = comboFromEvent(event);
  return combo !== null && BROWSER_KEYS.has(norm(combo));
}

/** 押し続けている間、くり返してよい操作。 */
export const REPEATABLE: ReadonlySet<ShortcutAction> = new Set([
  "chunkStartEarlier", "chunkStartLater", "chunkEndEarlier", "chunkEndLater",
  "seekBack", "seekForward", "slower", "faster", "volumeUp", "volumeDown", "zoomIn", "zoomOut",
  "bodyLarger", "bodySmaller",
]);

/** 入力中でも効かせてよい組み合わせ（Ctrl・Alt 付き、またはファンクションキー）。 */
export function isCommandCombo(event: KeyEventLike): boolean {
  return (
    event.ctrlKey ||
    event.metaKey ||
    event.altKey ||
    /^F([1-9]|1[0-9]|2[0-4])$/.test(event.key)
  );
}
