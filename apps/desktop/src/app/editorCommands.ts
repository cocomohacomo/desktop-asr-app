import { t } from "../locales/index.ts";
import type { ShortcutAction } from "./keyboardShortcuts.ts";

/** 再生ツールバーの、値や選択を持つコマンド（ショートカットの操作とは別に置く）。 */
export type EditorValue = "loop" | "rate" | "volume";
/** 押すものではない表示と、OS 標準の操作（キーの割り当てが無い）。 */
export type EditorExtra = "documentName" | "saveState" | "copySelection" | "pasteText";
export type MenuCommandId = ShortcutAction | EditorExtra;
export type EditorCommandId = ShortcutAction | EditorValue;

interface CommandText<T> {
  id: T;
  /** ボタンに出す短い名前（設定の一覧でも同じ名前を使う）。 */
  text: string;
  /** 押すと何が起きるか。 */
  tip: string;
}

/** 再生ツールバーのボタン（並び順は決まっていて、出す・隠すだけを選べる）。 */
export interface PlayerCommand extends CommandText<EditorCommandId> {
  /** はじめから出すか。 */
  shown: boolean;
}

export const PLAYER_COMMANDS: readonly PlayerCommand[] = [
  { id: "seekBack", text: t("editorCommands.seekBackText"), tip: t("editorCommands.seekBackTip"), shown: true },
  { id: "togglePlayback", text: t("editorCommands.togglePlaybackText"), tip: t("editorCommands.togglePlaybackTip"), shown: true },
  { id: "seekForward", text: t("editorCommands.seekForwardText"), tip: t("editorCommands.seekForwardTip"), shown: true },
  { id: "stopPlayback", text: t("editorCommands.stopPlaybackText"), tip: t("editorCommands.stopPlaybackTip"), shown: false },
  { id: "loop", text: t("editorCommands.loopText"), tip: t("editorCommands.loopTip"), shown: true },
  { id: "rate", text: t("editorCommands.rateText"), tip: t("editorCommands.rateTip"), shown: true },
  { id: "volume", text: t("editorCommands.volumeText"), tip: t("editorCommands.volumeTip"), shown: true },
];

/**
 * クイックメニューとサイドメニューに置けるコマンド。置いていないものも、キーか本文の右クリックで使える。
 * 録音中の休止・停止と、文字起こしの停止は、選ばなくても動いている間はいつも出す。
 */
export const MENU_COMMANDS: readonly CommandText<MenuCommandId>[] = [
  { id: "home", text: t("common.home"), tip: t("editorCommands.homeTip") },
  { id: "save", text: t("common.save"), tip: t("editorCommands.saveTip") },
  { id: "saveAs", text: t("common.saveAs"), tip: t("editorCommands.saveAsTip") },
  { id: "undo", text: t("common.undo"), tip: t("editorCommands.undoTip") },
  { id: "redo", text: t("editorCommands.redoText"), tip: t("editorCommands.redoTip") },
  { id: "copyAll", text: t("editorCommands.copyAllText"), tip: t("editorCommands.copyAllTip") },
  { id: "documentName", text: t("editorCommands.documentNameText"), tip: t("editorCommands.documentNameTip") },
  { id: "projectInfo", text: t("editorCommands.projectInfoText"), tip: t("editorCommands.projectInfoTip") },
  { id: "saveState", text: t("editorCommands.saveStateText"), tip: t("editorCommands.saveStateTip") },
  { id: "findInText", text: t("editorCommands.findInTextText"), tip: t("editorCommands.findInTextTip") },
  { id: "exportText", text: t("editorCommands.exportTextText"), tip: t("editorCommands.exportTextTip") },
  { id: "openSettings", text: t("common.settings"), tip: t("editorCommands.openSettingsTip") },
  { id: "copyWithSpeakers", text: t("editorCommands.copyWithSpeakersText"), tip: t("editorCommands.copyWithSpeakersTip") },
  { id: "copySelection", text: t("editorCommands.copySelectionText"), tip: t("editorCommands.copySelectionTip") },
  { id: "pasteText", text: t("editorCommands.pasteTextText"), tip: t("editorCommands.pasteTextTip") },
  { id: "openProject", text: t("editorCommands.openProjectText"), tip: t("editorCommands.openProjectTip") },
  { id: "newProject", text: t("editorCommands.newProjectText"), tip: t("editorCommands.newProjectTip") },
  { id: "newRecording", text: t("editorCommands.newRecordingText"), tip: t("editorCommands.newRecordingTip") },
  { id: "reserveRecording", text: t("editorCommands.reserveRecordingText"), tip: t("editorCommands.reserveRecordingTip") },
  { id: "importAudio", text: t("editorCommands.importAudioText"), tip: t("editorCommands.importAudioTip") },
  { id: "importVideo", text: t("editorCommands.importVideoText"), tip: t("editorCommands.importVideoTip") },
  { id: "openMiniWindow", text: t("editorCommands.openMiniWindowText"), tip: t("editorCommands.openMiniWindowTip") },
  { id: "nextReview", text: t("editorCommands.nextReviewText"), tip: t("editorCommands.nextReviewTip") },
  { id: "editNote", text: t("editorCommands.editNoteText"), tip: t("editorCommands.editNoteTip") },
  { id: "toggleProofread", text: t("editorCommands.toggleProofreadText"), tip: t("editorCommands.toggleProofreadTip") },
  { id: "openDictionaries", text: t("editorCommands.openDictionariesText"), tip: t("editorCommands.openDictionariesTip") },
  { id: "openVoiceprints", text: t("editorCommands.openVoiceprintsText"), tip: t("editorCommands.openVoiceprintsTip") },
  { id: "toggleSpeakerNames", text: t("editorCommands.toggleSpeakerNamesText"), tip: t("editorCommands.toggleSpeakerNamesTip") },
  { id: "focusMode", text: t("editorCommands.focusModeText"), tip: t("editorCommands.focusModeTip") },
  { id: "toggleTheme", text: t("editorCommands.toggleThemeText"), tip: t("editorCommands.toggleThemeTip") },
  { id: "zoomIn", text: t("editorCommands.zoomInText"), tip: t("editorCommands.zoomInTip") },
  { id: "zoomOut", text: t("editorCommands.zoomOutText"), tip: t("editorCommands.zoomOutTip") },
  { id: "toggleTimelineClock", text: t("editorCommands.toggleTimelineClockText"), tip: t("editorCommands.toggleTimelineClockTip") },
  { id: "shortcutList", text: t("editorCommands.shortcutListText"), tip: t("editorCommands.shortcutListTip") },
];

/** サイドメニューの見出し（押すとパネルを開く）。 */
export type SidePanelTab = "projectInfo" | "segment" | "speakers" | "dictionary" | "history";
export type SideItemId = SidePanelTab | Exclude<MenuCommandId, "documentName" | "saveState">;

export const SIDE_PANELS: readonly CommandText<SidePanelTab>[] = [
  { id: "projectInfo", text: t("editorCommands.projectInfoText"), tip: t("editorCommands.projectInfoTip") },
  { id: "segment", text: t("editorCommands.segmentText"), tip: t("editorCommands.segmentTip") },
  { id: "speakers", text: t("common.speaker"), tip: t("editorCommands.speakersTip") },
  { id: "dictionary", text: t("common.dictionary"), tip: t("editorCommands.dictionaryTip") },
  { id: "history", text: t("editorCommands.historyText"), tip: t("editorCommands.historyTip") },
];

/** サイドメニューに置けるもの（パネルの見出しと、押すとすぐ行うコマンド）。 */
export const SIDE_ITEMS: readonly CommandText<SideItemId>[] = [
  ...SIDE_PANELS,
  ...MENU_COMMANDS.filter(
    (c): c is CommandText<Exclude<SideItemId, SidePanelTab>> =>
      c.id !== "projectInfo" && c.id !== "documentName" && c.id !== "saveState",
  ),
];

export const QUICK_PLACES = [
  { id: "left", text: t("editorCommands.leftText") },
  { id: "center", text: t("editorCommands.centerText") },
  { id: "right", text: t("editorCommands.rightText") },
] as const;
export type QuickPlace = (typeof QUICK_PLACES)[number]["id"];

/** クイックメニューの割り付け（左・中央・右の、並び順）。 */
export type QuickLayout = Record<QuickPlace, readonly MenuCommandId[]>;

export const DEFAULT_QUICK: QuickLayout = {
  left: ["home", "save", "undo", "redo", "copyAll"],
  center: ["documentName", "saveState"],
  right: ["findInText", "exportText", "openSettings"],
};
/** 既定を変えた回数。前の既定のまま使っていた人だけを、新しい既定へ移すのに使う。 */
export const QUICK_REV = 2;
const FIRST_QUICK_CENTER = "documentName,projectInfo,saveState";
export const DEFAULT_SIDE: readonly SideItemId[] = SIDE_PANELS.map((p) => p.id);

const MENU_IDS: ReadonlySet<unknown> = new Set(MENU_COMMANDS.map((c) => c.id));
const SIDE_IDS: ReadonlySet<unknown> = new Set(SIDE_ITEMS.map((c) => c.id));

/** 知っているものを 1 度ずつ、並び順のまま残す。 */
function knownOnce<T>(value: unknown, known: ReadonlySet<unknown>, seen: Set<unknown>): T[] {
  if (!Array.isArray(value)) return [];
  return value.filter((id) => known.has(id) && !seen.has(id) && seen.add(id)) as T[];
}

/** 保存した割り付け。壊れていれば既定、知らない名前と 2 度目は捨てる。`rev` は保存したときの既定の版。 */
export function parseQuickLayout(value: unknown, rev: unknown = QUICK_REV): QuickLayout {
  if (!value || typeof value !== "object") return DEFAULT_QUICK;
  const saved = value as Record<string, unknown>;
  if (!QUICK_PLACES.every((p) => Array.isArray(saved[p.id]))) return DEFAULT_QUICK;
  const untouched =
    rev !== QUICK_REV &&
    String(saved.center) === FIRST_QUICK_CENTER &&
    String(saved.left) === String(DEFAULT_QUICK.left) &&
    String(saved.right) === String(DEFAULT_QUICK.right);
  if (untouched) return DEFAULT_QUICK;
  const seen = new Set<unknown>();
  return {
    left: knownOnce(saved.left, MENU_IDS, seen),
    center: knownOnce(saved.center, MENU_IDS, seen),
    right: knownOnce(saved.right, MENU_IDS, seen),
  };
}

export function parseSideItems(value: unknown): readonly SideItemId[] {
  return Array.isArray(value) ? knownOnce(value, SIDE_IDS, new Set()) : DEFAULT_SIDE;
}

/** 再生ツールバーで、既定から変えたものだけを覚える（後から足したコマンドは、その既定で出る）。 */
export type CommandChoices = Partial<Record<EditorCommandId, boolean>>;

/** 保存した値のうち、今あるコマンドで既定と違うものだけを残す。 */
export function parseCommandChoices(value: unknown): CommandChoices {
  if (!value || typeof value !== "object") return {};
  const saved = value as Record<string, unknown>;
  const choices: CommandChoices = {};
  for (const { id, shown } of PLAYER_COMMANDS) {
    const choice = Object.hasOwn(saved, id) ? saved[id] : undefined;
    if (typeof choice === "boolean" && choice !== shown) choices[id] = choice;
  }
  return choices;
}

/** 再生ツールバーにそのボタンを出すか。 */
export function commandShown(choices: CommandChoices, id: EditorCommandId): boolean {
  return choices[id] ?? PLAYER_COMMANDS.find((c) => c.id === id)?.shown ?? false;
}
