import {
  edgeCrossingStep,
  suppressesStructureEdit,
} from "./documentSelection.ts";
import type { ShortcutAction } from "./keyboardShortcuts.ts";

/**
 * 本文のキー操作を一か所で決める。
 * 呼び出し側は返った操作だけを実行する。
 */
export type EditKeySurface =
  | "window"
  | "transcript-capture"
  | "transcript-body"
  | "segment";

export interface EditKeyInput {
  surface: EditKeySurface;
  key: string;
  shiftKey: boolean;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  composing: boolean;
  /** 選択が折りたたまれていない。 */
  hasRange: boolean;
  inSegmentText: boolean;
  inField: boolean;
  typing: boolean;
  /** キャレットが本文にあり、その発話に未確定の入力が無い（Undo/Redo をコアに渡せる）。 */
  cleanSegment?: boolean;
  /** Ctrl・Alt 付きかファンクションキー（入力中でも効かせてよい）。 */
  commandCombo?: boolean;
  readOnly: boolean;
  shortcut: ShortcutAction | "none";
  /** 折りたたまれたキャレットが本文の先頭。 */
  atStart: boolean;
  /** 折りたたまれたキャレットが本文の末尾。 */
  atEnd: boolean;
  keyCode?: number;
}

export type EditKeyAction =
  | { type: "ignore" }
  | { type: "split" }
  | { type: "merge" }
  | { type: "commit" }
  | { type: "restore" }
  | { type: "vertical"; direction: -1 | 1; extend: boolean }
  | { type: "cross-segment"; step: -1 | 1 }
  /** 発話の先頭で Backspace（-1）・末尾で Delete（1）: 隣の発話と結合する。 */
  | { type: "join"; direction: -1 | 1 }
  | { type: "focus-text"; direction: -1 | 1 }
  | { type: "shortcut"; action: ShortcutAction };

function commandModifier(input: EditKeyInput): boolean {
  return input.altKey || input.ctrlKey || input.metaKey;
}

function arrowDirection(key: string): -1 | 1 | null {
  if (key === "ArrowLeft" || key === "ArrowUp") return -1;
  if (key === "ArrowRight" || key === "ArrowDown") return 1;
  return null;
}

/** キーと範囲の有無から、分割・結合・移動・ショートカットのどれかを返す。 */
export function decideEditKey(input: EditKeyInput): EditKeyAction {
  if (input.surface === "window") {
    if (input.shortcut === "none" || input.composing) return { type: "ignore" };
    if (input.typing) {
      const history = input.shortcut === "undo" || input.shortcut === "redo";
      // 取り消しは、未確定の入力が無い発話の上だけ文書の履歴へ（それ以外はブラウザ標準）。
      if (history ? !input.cleanSegment : !input.commandCombo) {
        return { type: "ignore" };
      }
    }
    return { type: "shortcut", action: input.shortcut };
  }

  if (input.surface === "transcript-body") {
    const direction = arrowDirection(input.key);
    if (
      direction &&
      // Shift+矢印は本文側の選択を伸ばす（編集欄へ移ると選択が消える）。
      !input.shiftKey &&
      !input.composing &&
      !input.inSegmentText &&
      !input.inField &&
      !commandModifier(input)
    ) {
      return { type: "focus-text", direction };
    }
    return { type: "ignore" };
  }

  if (
    suppressesStructureEdit({
      composing: input.composing,
      key: input.key,
      keyCode: input.keyCode,
    }) ||
    input.readOnly
  ) {
    return { type: "ignore" };
  }

  if (input.surface === "transcript-capture") {
    if (commandModifier(input) || !input.shiftKey || input.key !== "Enter") {
      return { type: "ignore" };
    }
    return { type: input.hasRange ? "merge" : "split" };
  }

  if (input.key === "Enter") {
    if (input.shiftKey || commandModifier(input)) return { type: "ignore" };
    return { type: "commit" };
  }
  if (input.key === "Escape") {
    if (input.shiftKey || commandModifier(input)) return { type: "ignore" };
    return { type: "restore" };
  }
  if (input.key === "ArrowUp" || input.key === "ArrowDown") {
    if (commandModifier(input)) return { type: "ignore" };
    return {
      type: "vertical",
      direction: input.key === "ArrowUp" ? -1 : 1,
      extend: input.shiftKey,
    };
  }
  if (input.shiftKey || commandModifier(input)) return { type: "ignore" };
  if (!input.hasRange && input.key === "Backspace" && input.atStart) {
    return { type: "join", direction: -1 };
  }
  if (!input.hasRange && input.key === "Delete" && input.atEnd) {
    return { type: "join", direction: 1 };
  }
  const step = edgeCrossingStep(
    input.key,
    !input.hasRange,
    input.atStart,
    input.atEnd,
  );
  if (step) return { type: "cross-segment", step };
  return { type: "ignore" };
}
