/** 主要操作のキーボード一覧（リリース判定 7）。 */
export const KEYBOARD_SHORTCUTS = [
  { keys: "Ctrl+S", action: "保存" },
  { keys: "Ctrl+Z", action: "元に戻す" },
  { keys: "Ctrl+Y / Ctrl+Shift+Z", action: "やり直す" },
  { keys: "Ctrl+O", action: "ホーム（プロジェクト）" },
  { keys: "Enter（編集中）", action: "Segment 確定" },
  { keys: "Esc（編集中）", action: "Segment 破棄" },
  { keys: "Tab", action: "フォーカス移動" },
] as const;

export type ShortcutAction =
  | "save"
  | "undo"
  | "redo"
  | "home"
  | "none";

export function shortcutActionFromEvent(
  event: Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "shiftKey">,
): ShortcutAction {
  const mod = event.ctrlKey || event.metaKey;
  if (!mod) return "none";
  const key = event.key.toLowerCase();
  if (key === "s") return "save";
  if (key === "z" && event.shiftKey) return "redo";
  if (key === "y") return "redo";
  if (key === "z") return "undo";
  if (key === "o") return "home";
  return "none";
}
