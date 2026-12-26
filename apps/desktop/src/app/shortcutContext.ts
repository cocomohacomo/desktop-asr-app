import type { Bindings, ShortcutAction } from "./keyboardShortcuts.ts";

/**
 * ショートカットの表示（画面下, v3.0）で出す、いまフォーカスのある場所でよく使うキー。
 * 場所は `data-shortcut-context`（メニュー・名前欄・検索バー）、境界のつまみ、本文から決める。
 */
export type ShortcutContext = "text" | "range" | "name" | "boundary" | "find" | "menu" | "general";

export const CONTEXT_LABEL: Record<ShortcutContext, string> = {
  text: "本文",
  range: "本文（範囲選択中）",
  name: "話者の名前欄",
  boundary: "タイムラインの境界",
  find: "本文内の検索",
  menu: "コマンドメニュー",
  general: "編集画面",
};

/** フォーカスのある要素と本文の選択から、場所を決める。 */
export function shortcutContextOf(
  active: Element | null,
  selection: Pick<Selection, "isCollapsed" | "rangeCount"> | null,
): ShortcutContext {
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

/** 場所ごとのよく使うキー。変更できる操作は今の割り当てを引く（割り当てが無ければ出さない）。 */
export function shortcutHints(context: ShortcutContext, bindings: Bindings): ShortcutHint[] {
  const k = (action: ShortcutAction, label: string): ShortcutHint[] =>
    bindings[action].length > 0 ? [{ keys: bindings[action].join(" / "), label }] : [];
  const fixed = (keys: string, label: string): ShortcutHint[] => [{ keys, label }];
  switch (context) {
    case "text":
      return [
        ...fixed("Enter", "改段落（話者はそのまま）"),
        ...fixed("Shift+Enter", "改段落して別の話者にする"),
        ...fixed("Backspace / Delete（段落の端）", "前 / 次の段落とつなげる"),
        ...k("commandMenu", "コマンドメニュー（話者・提案・操作）"),
        ...fixed("Alt+1〜9 / Alt+0", "話者を割り当て / 未割当"),
        ...k("renameSpeaker", "段落の話者名を直す"),
        ...k("togglePlayback", "ここから再生 / 停止"),
        ...k("prevSegmentPlay", "前の発話を再生"),
        ...k("nextSegmentPlay", "次の発話を再生"),
        ...k("seekBack", "3 秒戻る"),
        ...k("seekForward", "3 秒進む"),
        ...k("nextReview", "次の要確認箇所"),
        ...k("focusBoundary", "近くの境界を動かす"),
        ...k("findInText", "本文内を検索"),
        ...k("undo", "元に戻す"),
      ];
    case "range":
      return [
        ...fixed("Shift+Enter", "選択範囲の発話を結合"),
        ...k("commandMenu", "コマンドメニュー（結合・話者・再認識）"),
        ...fixed("Alt+1〜9 / Alt+0", "範囲の発話に話者を割り当て / 未割当"),
        ...fixed("Shift+←→↑↓", "範囲を伸ばす・縮める"),
        ...fixed("Ctrl+C / Ctrl+X", "コピー / 切り取り"),
        ...fixed("Esc", "選択を解除"),
      ];
    case "name":
      return [
        ...fixed("Enter", "確定（新しい名前なら話者を作る）"),
        ...fixed("↑↓", "候補を選ぶ"),
        ...fixed("Tab", "候補で補って確定"),
        ...fixed("空欄で Enter", "未割当にする"),
        ...fixed("Esc", "取消して本文へ"),
      ];
    case "boundary":
      return [
        ...fixed("↑↓ / ドラッグ", "境界を動かす（Shift で 10 ms ずつ）"),
        ...fixed("←→ / Tab", "隣の境界へ"),
        ...fixed("Shift+←→", "隣のチャンク境界へ"),
        ...fixed("Enter", "確定（チャンク境界は前後を再認識）"),
        ...fixed("Esc", "取消（もう一度で本文へ）"),
        ...fixed("Ctrl+= / Ctrl+- / Ctrl+0", "拡大 / 縮小 / 元に戻す"),
        ...k("togglePlayback", "再生 / 停止"),
      ];
    case "find":
      return [
        ...fixed("Enter / F3", "次の一致"),
        ...fixed("Shift+Enter / Shift+F3", "前の一致"),
        ...fixed("Esc", "閉じて一致を選ぶ"),
        ...k("searchHistory", "一致の一覧"),
      ];
    case "menu":
      return [
        ...fixed("文字を打つ", "絞り込み（無い名前は新しい話者）"),
        ...fixed("↑↓", "選ぶ"),
        ...fixed("Enter", "実行"),
        ...fixed("Del", "提案を却下"),
        ...fixed("Alt+1〜9 / Alt+0", "話者を割り当て"),
        ...fixed("Esc", "閉じて本文へ"),
      ];
    case "general":
      return [
        ...k("save", "保存"),
        ...k("undo", "元に戻す"),
        ...k("redo", "やり直す"),
        ...k("togglePlayback", "再生 / 停止"),
        ...k("findInText", "本文内を検索"),
        ...k("searchHistory", "検索履歴"),
        ...k("home", "ワークスペース"),
        ...k("openSettings", "設定"),
        ...k("shortcutList", "このキー操作の表示"),
      ];
  }
}
