import {
  edgeCrossingStep,
  suppressesStructureEdit,
} from "./documentSelection.ts";
import type { CaretMove } from "./bodyCaret.ts";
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
  /** 本文で打った文字をブラウザの取り消しで戻した直後（やり直しもブラウザに任せる）。 */
  redoable?: boolean;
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

/** キーイベントから、判断に使う値を取り出す。 */
export function keyInput(
  event: Pick<EditKeyInput, "key" | "shiftKey" | "altKey" | "ctrlKey" | "metaKey">,
  composing: boolean,
) {
  const { key, shiftKey, altKey, ctrlKey, metaKey } = event;
  return { key, shiftKey, altKey, ctrlKey, metaKey, composing };
}

export type EditKeyAction =
  | { type: "ignore" }
  | { type: "split" }
  | { type: "merge" }
  /** Enter: 話者はそのままで改段落。 */
  | { type: "break" }
  /** Home/End・Ctrl+矢印・PageUp/Down など。発話の端で止めずに動かす。 */
  | { type: "move"; move: CaretMove; extend: boolean }
  | { type: "vertical"; direction: -1 | 1; extend: boolean }
  | { type: "cross-segment"; step: -1 | 1 }
  /**
   * 発話の先頭で Backspace（-1）・末尾で Delete（1）: 境目の向こうの 1 文字（word なら 1 語）を消す。
   * 段落の境目なら前の段落へつなげる。
   */
  | { type: "join"; direction: -1 | 1; word: boolean }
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

/** 段落・文書を 1 つの文章として動かすキー。 */
export function caretMove(
  input: Pick<EditKeyInput, "key" | "altKey" | "ctrlKey" | "metaKey">,
): CaretMove | null {
  if (input.altKey || input.metaKey) return null;
  switch (input.key) {
    case "Home":
      return input.ctrlKey ? "docStart" : "lineStart";
    case "End":
      return input.ctrlKey ? "docEnd" : "lineEnd";
    case "ArrowLeft":
      return input.ctrlKey ? "wordLeft" : null;
    case "ArrowRight":
      return input.ctrlKey ? "wordRight" : null;
    case "PageUp":
      return input.ctrlKey ? null : "pageUp";
    case "PageDown":
      return input.ctrlKey ? null : "pageDown";
    default:
      return null;
  }
}

/** キーと範囲の有無から、分割・結合・移動・ショートカットのどれかを返す。 */
export function decideEditKey(input: EditKeyInput): EditKeyAction {
  if (input.surface === "window") {
    if (input.shortcut === "none" || input.composing) return { type: "ignore" };
    if (input.typing) {
      const history = input.shortcut === "undo" || input.shortcut === "redo";
      // 取り消しは、未確定の入力が無い発話の上だけ文書の履歴へ（それ以外はブラウザ標準）。
      const native = !input.cleanSegment || (input.shortcut === "redo" && input.redoable);
      if (history ? native : !input.commandCombo) {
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
    return { type: "break" };
  }
  const move = caretMove(input);
  if (move) return { type: "move", move, extend: input.shiftKey };
  if (input.key === "ArrowUp" || input.key === "ArrowDown") {
    if (commandModifier(input)) return { type: "ignore" };
    return {
      type: "vertical",
      direction: input.key === "ArrowUp" ? -1 : 1,
      extend: input.shiftKey,
    };
  }
  if (!input.hasRange && !input.altKey && !input.metaKey) {
    // Shift+Backspace は Backspace と同じ。Shift+Delete は切り取り（ブラウザ標準）。
    if (input.key === "Backspace" && input.atStart) {
      return { type: "join", direction: -1, word: input.ctrlKey };
    }
    if (input.key === "Delete" && input.atEnd && !input.shiftKey) {
      return { type: "join", direction: 1, word: input.ctrlKey };
    }
  }
  if (input.shiftKey || commandModifier(input)) return { type: "ignore" };
  const step = edgeCrossingStep(
    input.key,
    !input.hasRange,
    input.atStart,
    input.atEnd,
  );
  if (step) return { type: "cross-segment", step };
  return { type: "ignore" };
}
