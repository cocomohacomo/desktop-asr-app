import { t } from "../locales/index.ts";
import { FINE_STEP_MS, RATE_STEP, SEEK_SECONDS } from "./steps.ts";
import { speakerKeysLabel, type Bindings, type ShortcutAction } from "./keyboardShortcuts.ts";

/**
 * ショートカットの表示（画面下, v3.0）で出す、いまフォーカスのある場所でよく使うキー。
 * 場所は `data-shortcut-context`（メニュー・名前欄・検索バー）、境界のつまみ、本文から決める。
 */
export type ShortcutContext = "text" | "range" | "name" | "boundary" | "find" | "menu" | "space" | "general";

export const CONTEXT_LABEL: Record<ShortcutContext, string> = {
  text: t("common.body"),
  range: t("shortcutContext.contextLabelRange"),
  name: t("shortcutContext.contextLabelName"),
  boundary: t("shortcutContext.contextLabelBoundary"),
  find: t("shortcutContext.contextLabelFind"),
  menu: t("shortcutContext.contextLabelMenu"),
  space: t("shortcutContext.contextLabelSpace"),
  general: t("shortcutContext.contextLabelGeneral"),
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
  if (active?.closest("[data-boundary-id]")) return "boundary";
  if (active?.closest("[data-transcript-body]")) {
    return selection && selection.rangeCount > 0 && !selection.isCollapsed ? "range" : "text";
  }
  return "general";
}

export interface ShortcutHint {
  keys: string;
  label: string;
}

/** Space を押している間に出すキー。 */
const SPACE_HINTS: readonly (readonly [ShortcutAction, string])[] = [
  ["playFromCaret", t("shortcutContext.spaceHintsPlayFromCaret")],
  ["togglePlayback", t("shortcutContext.spaceHintsTogglePlayback")],
  ["seekBack", t("keyboardShortcuts.seekBackLabel", { seconds: SEEK_SECONDS })],
  ["seekForward", t("keyboardShortcuts.seekForwardLabel", { seconds: SEEK_SECONDS })],
  ["chunkEndEarlier", t("shortcutContext.spaceHintsChunkEndEarlier")],
  ["chunkEndLater", t("shortcutContext.spaceHintsChunkEndLater")],
  ["chunkStartEarlier", t("shortcutContext.spaceHintsChunkStartEarlier")],
  ["chunkStartLater", t("shortcutContext.spaceHintsChunkStartLater")],
  ["slower", t("shortcutContext.spaceHintsSlower", { step: RATE_STEP })],
  ["faster", t("shortcutContext.spaceHintsFaster", { step: RATE_STEP })],
  ["slowPlayback", t("shortcutContext.spaceHintsSlowPlayback")],
  ["cyclePlaybackMode", t("shortcutContext.spaceHintsCyclePlaybackMode")],
  ["setLoopA", t("shortcutContext.spaceHintsSetLoopA")],
  ["setLoopB", t("shortcutContext.spaceHintsSetLoopB")],
  ["volumeUp", t("shortcutContext.spaceHintsVolumeUp")],
  ["volumeDown", t("shortcutContext.spaceHintsVolumeDown")],
];

/** Space を押している間に出すキー（Space の組み合わせに割り当てた操作だけ）。 */
function spaceHints(bindings: Bindings): ShortcutHint[] {
  return SPACE_HINTS.flatMap(([action, label]) => {
    const keys = bindings[action].filter((key) => /^(shift\+)?space\+/i.test(key));
    return keys.length > 0 ? [{ keys: keys.join(" / "), label }] : [];
  });
}

/** 場所ごとのよく使うキー。変更できる操作は今の割り当てを引く（割り当てが無ければ出さない）。 */
export function shortcutHints(context: ShortcutContext, bindings: Bindings): ShortcutHint[] {
  const k = (action: ShortcutAction, label: string): ShortcutHint[] =>
    bindings[action].length > 0 ? [{ keys: bindings[action].join(" / "), label }] : [];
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
        ...k("breakParagraph", t("shortcutContext.textBreakParagraph")),
        ...k("splitSpeaker", t("shortcutContext.textSplitSpeaker")),
        ...fixed(t("shortcutContext.joinKeys"), t("shortcutContext.join")),
        ...k("commandMenu", t("shortcutContext.textCommandMenu")),
        ...speakers(t("shortcutContext.assignOrClearSpeaker")),
        ...k("renameSpeaker", t("shortcutContext.textRenameSpeaker")),
        ...k("loopFromCaret", t("shortcutContext.textLoopFromCaret")),
        ...k("playFromCaret", t("shortcutContext.spaceHintsPlayFromCaret")),
        ...(spaceHints(bindings).length > 0
          ? fixed(t("shortcutContext.holdSpace"), t("shortcutContext.showPlaybackKeys"))
          : []),
        ...fixed("Shift+Space", t("shortcutContext.typeSpace")),
        ...k("nextReview", t("shortcutContext.textNextReview")),
        ...k("focusBoundary", t("shortcutContext.textFocusBoundary")),
        ...k("findInText", t("shortcutContext.textFindInText")),
        ...k("undo", t("common.undo")),
      ];
    case "range":
      return [
        ...k("recognizeAsChunk", t("shortcutContext.rangeRecognizeAsChunk")),
        ...k("reRecognizeSelection", t("shortcutContext.rangeReRecognizeSelection")),
        ...k("mergeSelection", t("shortcutContext.rangeMergeSelection")),
        ...k("commandMenu", t("shortcutContext.rangeCommandMenu")),
        ...speakers(t("shortcutContext.rangeAssignOrClear")),
        ...fixed("Shift+←→↑↓", t("shortcutContext.rangeExtend")),
        ...fixed("Ctrl+C / Ctrl+X", t("shortcutContext.rangeCopyCut")),
        ...fixed("Esc", t("shortcutContext.rangeEsc")),
      ];
    case "name":
      return [
        ...fixed("Enter", t("shortcutContext.nameEnter")),
        ...fixed("↑↓", t("shortcutContext.namePick")),
        ...fixed("Tab", t("shortcutContext.nameTab")),
        ...fixed(t("shortcutContext.nameEmptyEnter"), t("shortcutContext.nameClear")),
        ...fixed("Esc", t("shortcutContext.nameEsc")),
      ];
    case "boundary":
      return [
        ...pair(["boundaryEarlier", "boundaryLater"], t("shortcutContext.boundaryMove")),
        ...pair(["boundaryEarlierFine", "boundaryLaterFine"], t("shortcutContext.boundaryFine", { ms: FINE_STEP_MS })),
        ...pair(["boundaryPrev", "boundaryNext"], t("shortcutContext.boundaryNext")),
        ...pair(["boundaryPrevChunk", "boundaryNextChunk"], t("shortcutContext.boundaryNextChunk")),
        ...k("boundaryCommit", t("shortcutContext.boundaryBoundaryCommit")),
        ...fixed("Esc", t("shortcutContext.boundaryEsc")),
        ...k("zoomIn", t("shortcutContext.boundaryZoomIn")),
        ...k("zoomOut", t("shortcutContext.boundaryZoomOut")),
        ...k("zoomReset", t("shortcutContext.boundaryZoomReset")),
        ...k("loopFromCaret", t("shortcutContext.boundaryLoopFromCaret")),
      ];
    case "find":
      return [
        ...fixed(["Enter", ...bindings.findNext].join(" / "), t("shortcutContext.findNext")),
        ...fixed(["Shift+Enter", ...bindings.findPrev].join(" / "), t("shortcutContext.findPrevious")),
        ...fixed("Esc", t("shortcutContext.findEsc")),
        ...k("searchHistory", t("shortcutContext.findSearchHistory")),
      ];
    case "menu":
      return [
        ...fixed(t("shortcutContext.menuType"), t("shortcutContext.menuFilter")),
        ...fixed("↑↓", t("shortcutContext.menuPick")),
        ...fixed("Enter", t("shortcutContext.menuEnter")),
        ...fixed("Del", t("shortcutContext.menuDel")),
        ...speakers(t("shortcutContext.menuAssign")),
        ...fixed("Esc", t("shortcutContext.menuEsc")),
      ];
    case "space":
      return spaceHints(bindings);
    case "general":
      return [
        ...k("save", t("common.save")),
        ...k("undo", t("common.undo")),
        ...k("redo", t("shortcutContext.generalRedo")),
        ...k("loopFromCaret", t("shortcutContext.boundaryLoopFromCaret")),
        ...k("findInText", t("shortcutContext.textFindInText")),
        ...k("searchHistory", t("shortcutContext.generalSearchHistory")),
        ...k("home", t("shortcutContext.generalHome")),
        ...k("openSettings", t("common.settings")),
        ...k("shortcutList", t("shortcutContext.generalShortcutList")),
      ];
  }
}
