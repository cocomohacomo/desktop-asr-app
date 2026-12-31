import { CURSOR_FINE, CURSOR_STEP, speakerKeysLabel, type Bindings, type ShortcutAction } from "./keyboardShortcuts.ts";
import { BOUNDARY_FINE_MS, RATE_STEP, SEEK_SECONDS } from "./limits.ts";
import { SHORTCUT_NOTES } from "./shortcutNotes.ts";
import { tr } from "../i18n.ts";

/**
 * ショートカットの表示（画面下, v3.0）で出す、いまフォーカスのある場所でよく使うキー。
 * 場所は `data-shortcut-context`（メニュー・名前欄・検索バー）、タイムラインのカーソル、本文から決める。
 */
export type ShortcutContext = "text" | "range" | "name" | "timeline" | "boundary" | "find" | "menu" | "space" | "general";

export const CONTEXT_LABEL: Record<ShortcutContext, string> = {
  text: tr("common.body"),
  range: tr("shortcutContext.contextLabelRange"),
  name: tr("shortcutContext.contextLabelName"),
  timeline: tr("shortcutContext.contextLabelTimeline"),
  boundary: tr("shortcutContext.contextLabelBoundary"),
  find: tr("shortcutContext.contextLabelFind"),
  menu: tr("shortcutContext.contextLabelMenu"),
  space: tr("shortcutContext.contextLabelSpace"),
  general: tr("shortcutContext.contextLabelGeneral"),
};

/** フォーカスのある要素と本文の選択から、場所を決める。 */
export function shortcutContextOf(
  active: Element | null,
  selection: Pick<Selection, "isCollapsed" | "rangeCount"> | null,
): ShortcutContext {
  if (active?.ownerDocument.documentElement.hasAttribute("data-space-held")) return "space";
  const marked = active?.closest<HTMLElement>("[data-shortcut-context]")?.dataset
    .shortcutContext;
  if (marked === "name" || marked === "find" || marked === "menu") return marked;
  const cursor = active?.closest<HTMLElement>("[data-timeline-cursor]");
  if (cursor) return cursor.dataset.timelineCursor === "edge" ? "boundary" : "timeline";
  if (active?.closest("[data-transcript-body]")) {
    return selection && selection.rangeCount > 0 && !selection.isCollapsed ? "range" : "text";
  }
  return "general";
}

export interface ShortcutHint {
  keys: string;
  label: string;
  /** 載せたときの説明（割り当てを変えられる操作だけ）。 */
  note?: string;
}

/** Space を押している間に出すキー。 */
const SPACE_HINTS: readonly (readonly [ShortcutAction, string])[] = [
  ["playFromCaret", tr("shortcutContext.playFromCaretSpaceHints")],
  ["togglePlayback", tr("shortcutContext.togglePlaybackSpaceHints")],
  ["seekBack", tr("keyboardShortcuts.seekBackLabel", { seconds: SEEK_SECONDS })],
  ["seekForward", tr("keyboardShortcuts.seekForwardLabel", { seconds: SEEK_SECONDS })],
  ["chunkEndEarlier", tr("shortcutContext.chunkEndEarlierSpaceHints")],
  ["chunkEndLater", tr("shortcutContext.chunkEndLaterSpaceHints")],
  ["chunkStartEarlier", tr("shortcutContext.chunkStartEarlierSpaceHints")],
  ["chunkStartLater", tr("shortcutContext.chunkStartLaterSpaceHints")],
  ["toggleEditMode", tr("shortcutContext.toggleEditModeK")],
  ["splitAtPlayback", tr("shortcutContext.splitAtPlaybackSpaceHints")],
  ["recognizeAsChunk", tr("shortcutContext.rangeRecognizeAsChunkK")],
  ["newChunk", tr("keyboardShortcuts.newChunkLabel")],
  ["focusBoundary", tr("shortcutContext.textFocusBoundaryK")],
  ["editNote", tr("keyboardShortcuts.editNoteLabel")],
  ["assignSpeaker1", tr("shortcutContext.assignSpeakerSpaceHints")],
  ["slower", tr("shortcutContext.slowerSpaceHints", { step: RATE_STEP })],
  ["faster", tr("shortcutContext.fasterSpaceHints", { step: RATE_STEP })],
  ["slowPlayback", tr("shortcutContext.slowPlaybackSpaceHints")],
  ["cyclePlaybackMode", tr("shortcutContext.cyclePlaybackModeSpaceHints")],
  ["setLoopA", tr("shortcutContext.setLoopASpaceHints")],
  ["setLoopB", tr("shortcutContext.setLoopBSpaceHints")],
  ["volumeUp", tr("shortcutContext.volumeUpSpaceHints")],
  ["volumeDown", tr("shortcutContext.volumeDownSpaceHints")],
];

/** 場所ごとのよく使うキー。変更できる操作は今の割り当てを引く（割り当てが無ければ出さない）。 */
export function shortcutHints(context: ShortcutContext, bindings: Bindings): ShortcutHint[] {
  const k = (action: ShortcutAction, label: string): ShortcutHint[] =>
    bindings[action].length > 0 ? [{ keys: bindings[action].join(" / "), label, note: SHORTCUT_NOTES[action] }] : [];
  const fixed = (keys: string, label: string): ShortcutHint[] => [{ keys, label }];
  /** 向きだけが違う操作をまとめて出す。 */
  const pair = (actions: readonly ShortcutAction[], label: string): ShortcutHint[] => {
    const keys = actions.flatMap((action) => bindings[action]);
    return keys.length > 0 ? [{ keys: keys.join(" / "), label }] : [];
  };
  const speakers = (label: string): ShortcutHint[] => {
    const keys = speakerKeysLabel(bindings);
    return keys ? [{ keys, label }] : [];
  };
  switch (context) {
    case "text":
      return [
        ...k("breakParagraph", tr("shortcutContext.textBreakParagraphK")),
        ...k("splitSpeaker", tr("shortcutContext.textSplitSpeakerK")),
        ...fixed(tr("shortcutContext.textFixed"), tr("shortcutContext.textFixed2")),
        ...k("commandMenu", tr("shortcutContext.textCommandMenuK")),
        ...speakers(tr("shortcutContext.textSpeakers")),
        ...k("renameSpeaker", tr("shortcutContext.textRenameSpeakerK")),
        ...k("loopFromCaret", tr("shortcutContext.textLoopFromCaretK")),
        ...k("playFromCaret", tr("shortcutContext.playFromCaretSpaceHints")),
        ...fixed(tr("shortcutContext.textFixed3"), tr("shortcutContext.textFixed4")),
        ...fixed("Shift+Space", tr("shortcutContext.textFixed5")),
        ...k("nextReview", tr("common.nextReview")),
        ...k("focusBoundary", tr("shortcutContext.textFocusBoundaryK")),
        ...k("toggleEditMode", tr("shortcutContext.toggleEditModeK")),
        ...k("findInText", tr("common.findInText")),
        ...k("undo", tr("common.undo")),
      ];
    case "range":
      return [
        ...k("recognizeAsChunk", tr("shortcutContext.rangeRecognizeAsChunkK")),
        ...k("reRecognizeSelection", tr("shortcutContext.rangeReRecognizeSelectionK")),
        ...k("mergeSelection", tr("shortcutContext.rangeMergeSelectionK")),
        ...k("commandMenu", tr("shortcutContext.rangeCommandMenuK")),
        ...speakers(tr("shortcutContext.rangeSpeakers")),
        ...fixed("Shift+←→↑↓", tr("shortcutContext.rangeFixed")),
        ...fixed("Ctrl+C / Ctrl+X", tr("shortcutContext.rangeFixed2")),
        ...fixed("Esc", tr("shortcutContext.rangeEscFixed")),
      ];
    case "name":
      return [
        ...fixed("Enter", tr("shortcutContext.nameEnterFixed")),
        ...fixed("↑↓", tr("shortcutContext.nameFixed")),
        ...fixed("Tab", tr("shortcutContext.nameTabFixed")),
        ...fixed(tr("shortcutContext.nameFixed2"), tr("shortcutContext.nameFixed3")),
        ...fixed("Esc", tr("shortcutContext.nameEscFixed")),
      ];
    case "timeline":
      return [
        ...pair(["timelinePrev", "timelineNext"], tr("shortcutContext.timelineMove", { s: CURSOR_STEP })),
        ...pair(["timelinePrevFine", "timelineNextFine"], tr("shortcutContext.timelineFine", { s: CURSOR_FINE })),
        ...pair(["timelinePrevSegment", "timelineNextSegment"], tr("shortcutContext.timelineSegment")),
        ...pair(["timelinePrevChunk", "timelineNextChunk"], tr("shortcutContext.timelineChunk")),
        ...pair(["timelineExtendPrev", "timelineExtendNext"], tr("shortcutContext.timelineExtend")),
        ...pair(["timelineExtendPrevChunk", "timelineExtendNextChunk"], tr("shortcutContext.timelineExtendChunk")),
        ...pair(["timelinePrevGap", "timelineNextGap"], tr("shortcutContext.timelineGap")),
        ...k("timelineOpen", tr("shortcutContext.timelineOpen")),
        ...k("timelineMerge", tr("keyboardShortcuts.timelineMergeLabel")),
        ...pair(["timelineJoinPrev", "timelineClear"], tr("shortcutContext.timelineClear")),
        ...pair(["timelineSegmentStart", "timelineSegmentEnd"], tr("shortcutContext.timelineLine")),
        ...pair(["timelinePrevPage", "timelineNextPage"], tr("shortcutContext.timelinePage")),
        ...fixed("Ctrl+A / Ctrl+C", tr("shortcutContext.timelineCopy")),
        ...k("loopFromCaret", tr("shortcutContext.timelineLoop")),
        ...k("recognizeAsChunk", tr("shortcutContext.rangeRecognizeAsChunkK")),
        ...speakers(tr("shortcutContext.rangeSpeakers")),
        ...k("undo", tr("common.undo")),
        ...fixed("Esc", tr("shortcutContext.timelineEsc")),
      ];
    case "boundary":
      return [
        ...pair(["boundaryEarlier", "boundaryLater"], tr("shortcutContext.boundaryPair")),
        ...pair(["boundaryEarlierFine", "boundaryLaterFine"], tr("shortcutContext.boundaryPair2", { ms: BOUNDARY_FINE_MS })),
        ...pair(["boundaryPrev", "boundaryNext"], tr("shortcutContext.boundaryPair3")),
        ...pair(["boundaryPrevChunk", "boundaryNextChunk"], tr("shortcutContext.boundaryPair4")),
        ...k("boundaryCommit", tr("shortcutContext.boundaryBoundaryCommitK")),
        ...fixed("Esc", tr("shortcutContext.boundaryEscFixed")),
        ...k("zoomIn", tr("shortcutContext.boundaryZoomInK")),
        ...k("zoomOut", tr("shortcutContext.boundaryZoomOutK")),
        ...k("zoomReset", tr("shortcutContext.boundaryZoomResetK")),
        ...k("loopFromCaret", tr("shortcutContext.boundaryLoopFromCaretK")),
      ];
    case "find":
      return [
        ...fixed(["Enter", ...bindings.findNext].join(" / "), tr("shortcutContext.findFixed")),
        ...fixed(["Shift+Enter", ...bindings.findPrev].join(" / "), tr("shortcutContext.findFixed2")),
        ...fixed("Esc", tr("shortcutContext.findEscFixed")),
        ...k("searchHistory", tr("shortcutContext.findSearchHistoryK")),
      ];
    case "menu":
      return [
        ...fixed(tr("shortcutContext.menuFixed"), tr("shortcutContext.menuFixed2")),
        ...fixed("↑↓", tr("shortcutContext.menuFixed3")),
        ...fixed("Enter", tr("shortcutContext.menuEnterFixed")),
        ...fixed("Del", tr("shortcutContext.menuDelFixed")),
        ...speakers(tr("shortcutContext.menuSpeakers")),
        ...fixed("Esc", tr("shortcutContext.menuEscFixed")),
      ];
    case "space":
      return SPACE_HINTS.flatMap(([action, label]) => {
        const keys = bindings[action].filter((key) => /^(shift\+)?space\+/i.test(key));
        return keys.length > 0 ? [{ keys: keys.join(" / "), label, note: SHORTCUT_NOTES[action] }] : [];
      });
    case "general":
      return [
        ...k("save", tr("common.save")),
        ...k("undo", tr("common.undo")),
        ...k("redo", tr("common.redo")),
        ...k("loopFromCaret", tr("shortcutContext.boundaryLoopFromCaretK")),
        ...k("findInText", tr("common.findInText")),
        ...k("searchHistory", tr("shortcutContext.generalSearchHistoryK")),
        ...k("home", tr("shortcutContext.generalHomeK")),
        ...k("openSettings", tr("common.settings")),
        ...k("shortcutList", tr("shortcutContext.generalShortcutListK")),
      ];
  }
}
