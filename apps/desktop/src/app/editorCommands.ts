import type { ShortcutAction } from "./keyboardShortcuts.ts";
import { tr } from "../i18n.ts";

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
  { id: "seekBack", text: tr("editorCommands.seekBackText"), tip: tr("editorCommands.seekBackTip"), shown: true },
  { id: "togglePlayback", text: tr("common.play"), tip: tr("editorCommands.togglePlaybackTip"), shown: true },
  { id: "seekForward", text: tr("editorCommands.seekForwardText"), tip: tr("editorCommands.seekForwardTip"), shown: true },
  { id: "stopPlayback", text: tr("common.stop"), tip: tr("editorCommands.stopPlaybackTip"), shown: false },
  { id: "loop", text: tr("common.loop"), tip: tr("editorCommands.loopTip"), shown: true },
  { id: "rate", text: tr("editorCommands.rateText"), tip: tr("editorCommands.rateTip"), shown: true },
  { id: "volume", text: tr("editorCommands.volumeText"), tip: tr("editorCommands.volumeTip"), shown: true },
];

/**
 * クイックメニューとサイドメニューに置けるコマンド。置いていないものも、キーか本文の右クリックで使える。
 * 録音中の休止・停止と、文字起こしの停止は、選ばなくても動いている間はいつも出す。
 */
export const MENU_COMMANDS: readonly CommandText<MenuCommandId>[] = [
  { id: "home", text: tr("common.home"), tip: tr("editorCommands.homeTip") },
  { id: "save", text: tr("common.save"), tip: tr("editorCommands.saveTip") },
  { id: "saveAs", text: tr("common.saveAs"), tip: tr("editorCommands.saveAsTip") },
  { id: "undo", text: tr("common.undo"), tip: tr("editorCommands.undoTip") },
  { id: "redo", text: tr("editorCommands.redoText"), tip: tr("editorCommands.redoTip") },
  { id: "copyAll", text: tr("editorCommands.copyAllText"), tip: tr("editorCommands.copyAllTip") },
  { id: "documentName", text: tr("editorCommands.documentNameText"), tip: tr("editorCommands.documentNameTip") },
  { id: "projectInfo", text: tr("editorCommands.projectInfoText"), tip: tr("editorCommands.projectInfoTip") },
  { id: "saveState", text: tr("editorCommands.saveStateText"), tip: tr("editorCommands.saveStateTip") },
  { id: "findInText", text: tr("common.search"), tip: tr("editorCommands.findInTextTip") },
  { id: "exportText", text: tr("common.export"), tip: tr("editorCommands.exportTextTip") },
  { id: "openSettings", text: tr("common.settings"), tip: tr("editorCommands.openSettingsTip") },
  { id: "copyWithSpeakers", text: tr("editorCommands.copyWithSpeakersText"), tip: tr("editorCommands.copyWithSpeakersTip") },
  { id: "copySelection", text: tr("common.copy"), tip: tr("editorCommands.copySelectionTip") },
  { id: "pasteText", text: tr("common.paste"), tip: tr("editorCommands.pasteTextTip") },
  { id: "openProject", text: tr("common.open"), tip: tr("editorCommands.openProjectTip") },
  { id: "newProject", text: tr("editorCommands.newProjectText"), tip: tr("editorCommands.newProjectTip") },
  { id: "newRecording", text: tr("editorCommands.newRecordingText"), tip: tr("editorCommands.newRecordingTip") },
  { id: "reserveRecording", text: tr("editorCommands.reserveRecordingText"), tip: tr("editorCommands.reserveRecordingTip") },
  { id: "importAudio", text: tr("editorCommands.importAudioText"), tip: tr("editorCommands.importAudioTip") },
  { id: "importVideo", text: tr("editorCommands.importVideoText"), tip: tr("editorCommands.importVideoTip") },
  { id: "openMiniWindow", text: tr("editorCommands.openMiniWindowText"), tip: tr("editorCommands.openMiniWindowTip") },
  { id: "nextReview", text: tr("editorCommands.nextReviewText"), tip: tr("editorCommands.nextReviewTip") },
  { id: "editNote", text: tr("editorCommands.editNoteText"), tip: tr("editorCommands.editNoteTip") },
  { id: "toggleProofread", text: tr("editorCommands.toggleProofreadText"), tip: tr("editorCommands.toggleProofreadTip") },
  { id: "openDictionaries", text: tr("editorCommands.openDictionariesText"), tip: tr("editorCommands.openDictionariesTip") },
  { id: "openVoiceprints", text: tr("editorCommands.openVoiceprintsText"), tip: tr("editorCommands.openVoiceprintsTip") },
  { id: "toggleSpeakerNames", text: tr("editorCommands.toggleSpeakerNamesText"), tip: tr("editorCommands.toggleSpeakerNamesTip") },
  { id: "focusMode", text: tr("editorCommands.focusModeText"), tip: tr("editorCommands.focusModeTip") },
  { id: "toggleTheme", text: tr("editorCommands.toggleThemeText"), tip: tr("editorCommands.toggleThemeTip") },
  { id: "zoomIn", text: tr("editorCommands.zoomInText"), tip: tr("editorCommands.zoomInTip") },
  { id: "zoomOut", text: tr("editorCommands.zoomOutText"), tip: tr("editorCommands.zoomOutTip") },
  { id: "toggleTimelineClock", text: tr("editorCommands.toggleTimelineClockText"), tip: tr("editorCommands.toggleTimelineClockTip") },
  { id: "shortcutList", text: tr("editorCommands.shortcutListText"), tip: tr("editorCommands.shortcutListTip") },
];

/** サイドメニューの見出し（押すとパネルを開く）。 */
export type SidePanelTab = "projectInfo" | "segment" | "speakers" | "dictionary" | "history";
export type SideItemId = SidePanelTab | Exclude<MenuCommandId, "documentName" | "saveState">;

export const SIDE_PANELS: readonly CommandText<SidePanelTab>[] = [
  { id: "projectInfo", text: tr("editorCommands.projectInfoText"), tip: tr("editorCommands.projectInfoTip") },
  { id: "segment", text: tr("editorCommands.segmentText"), tip: tr("editorCommands.segmentTip") },
  { id: "speakers", text: tr("common.speaker"), tip: tr("editorCommands.speakersTip") },
  { id: "dictionary", text: tr("common.dictionary"), tip: tr("editorCommands.dictionaryTip") },
  { id: "history", text: tr("editorCommands.historyText"), tip: tr("editorCommands.historyTip") },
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
  { id: "left", text: tr("editorCommands.leftText") },
  { id: "center", text: tr("editorCommands.centerText") },
  { id: "right", text: tr("editorCommands.rightText") },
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
