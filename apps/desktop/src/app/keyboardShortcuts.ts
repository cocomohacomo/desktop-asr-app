/** 主要操作のキーボード一覧（リリース判定 7 / 16.34.1）。 */
export const KEYBOARD_SHORTCUTS = [
  { keys: "Ctrl+S", action: "保存" },
  { keys: "Ctrl+Z", action: "元に戻す" },
  { keys: "Ctrl+Y / Ctrl+Shift+Z", action: "やり直す" },
  { keys: "Ctrl+O", action: "ホーム（プロジェクト）" },
  { keys: "Space（入力中以外）", action: "再生 / 停止" },
  { keys: "Ctrl+Shift+R", action: "文字起こし開始" },
  { keys: "Ctrl+1 / 2 / 3", action: "左ペイン / 波形 / 右ペインの開閉" },
  { keys: "Enter / F2（Segment）", action: "編集開始" },
  { keys: "Enter（編集中）", action: "Segment 確定" },
  { keys: "Esc（編集中・仮操作）", action: "破棄 / 仮境界取消" },
  { keys: "Shift+↑↓（波形）", action: "仮境界を微調整" },
  { keys: "Shift+←→（チャンク）", action: "隣接 Chunk を選択拡張" },
  { keys: "Enter（チャンク選択）", action: "再認識確認" },
  { keys: "M（チャンク選択）", action: "隣り合う Chunk を結合" },
  { keys: "Shift+↑↓（本文）", action: "文字範囲選択（標準）" },
  { keys: "Tab", action: "フォーカス移動（フォーカスリング表示）" },
] as const;

export type ShortcutAction =
  | "save"
  | "undo"
  | "redo"
  | "home"
  | "togglePlayback"
  | "startRecognition"
  | "toggleLeft"
  | "toggleWaveform"
  | "toggleRight"
  | "none";

/**
 * グローバル修飾キー操作。Space / ペイン固有キーは呼び出し側で扱う。
 * 16.22.5: 本文入力中は文字入力を妨げない。
 */
export function shortcutActionFromEvent(
  event: Pick<
    KeyboardEvent,
    "key" | "ctrlKey" | "metaKey" | "shiftKey" | "altKey"
  >,
): ShortcutAction {
  const mod = event.ctrlKey || event.metaKey;
  const key = event.key.toLowerCase();

  if (mod && key === "s") return "save";
  if (mod && key === "z" && event.shiftKey) return "redo";
  if (mod && key === "y") return "redo";
  if (mod && key === "z") return "undo";
  if (mod && key === "o") return "home";
  if (mod && event.shiftKey && key === "r") return "startRecognition";
  if (mod && !event.shiftKey && key === "1") return "toggleLeft";
  if (mod && !event.shiftKey && key === "2") return "toggleWaveform";
  if (mod && !event.shiftKey && key === "3") return "toggleRight";
  if (!mod && !event.altKey && key === " ") return "togglePlayback";
  return "none";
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
