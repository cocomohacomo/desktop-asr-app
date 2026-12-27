import { speakerKeysLabel, type Bindings, type ShortcutAction } from "./keyboardShortcuts.ts";

/**
 * ショートカットの表示（画面下, v3.0）で出す、いまフォーカスのある場所でよく使うキー。
 * 場所は `data-shortcut-context`（メニュー・名前欄・検索バー）、境界のつまみ、本文から決める。
 */
export type ShortcutContext = "text" | "range" | "name" | "boundary" | "find" | "menu" | "space" | "general";

export const CONTEXT_LABEL: Record<ShortcutContext, string> = {
  text: "本文",
  range: "本文（範囲選択中）",
  name: "話者の名前欄",
  boundary: "タイムラインの境界",
  find: "本文内の検索",
  menu: "コマンドメニュー",
  space: "Space を押している間",
  general: "編集画面",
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
  ["playFromCaret", "ここから続けて再生 / 停止"],
  ["togglePlayback", "止めた所から再開 / 一時停止"],
  ["seekBack", "3 秒戻る"],
  ["seekForward", "3 秒進む"],
  ["chunkEndEarlier", "チャンクの終了を前へ"],
  ["chunkEndLater", "チャンクの終了を後ろへ"],
  ["chunkStartEarlier", "チャンクの開始を前へ"],
  ["chunkStartLater", "チャンクの開始を後ろへ"],
  ["slower", "0.1 倍遅く"],
  ["faster", "0.1 倍速く"],
  ["slowPlayback", "聞き直しの速さ / 1.0×"],
  ["cyclePlaybackMode", "ループを切り替え"],
  ["setLoopA", "A を置く"],
  ["setLoopB", "B を置く"],
  ["volumeUp", "音量を上げる"],
  ["volumeDown", "音量を下げる"],
];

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
        ...k("breakParagraph", "改段落（話者はそのまま）"),
        ...k("splitSpeaker", "改段落して別の話者にする"),
        ...fixed("Backspace / Delete（段落の端）", "前 / 次の段落とつなげる"),
        ...k("commandMenu", "コマンドメニュー（話者・提案・操作）"),
        ...speakers("話者を割り当て / 未割当"),
        ...k("renameSpeaker", "段落の話者名を直す"),
        ...k("loopFromCaret", "ここから発話をくり返し再生 / 停止"),
        ...k("playFromCaret", "ここから続けて再生 / 停止"),
        ...fixed("Space を押したまま", "再生とチャンク境界のキーを表示"),
        ...fixed("Shift+Space", "空白を入力"),
        ...k("nextReview", "次の要確認箇所"),
        ...k("focusBoundary", "近くの境界を動かす"),
        ...k("findInText", "本文内を検索"),
        ...k("undo", "元に戻す"),
      ];
    case "range":
      return [
        ...k("recognizeAsChunk", "選択範囲を1つのチャンクに切り出して再認識"),
        ...k("reRecognizeSelection", "選んだ文字を再認識"),
        ...k("mergeSelection", "選択範囲の発話を結合"),
        ...k("commandMenu", "コマンドメニュー（右クリックでも開く）"),
        ...speakers("範囲の発話に話者を割り当て / 未割当"),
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
        ...pair(["boundaryEarlier", "boundaryLater"], "境界を動かす（ドラッグでも）"),
        ...pair(["boundaryEarlierFine", "boundaryLaterFine"], "10 ms ずつ動かす"),
        ...pair(["boundaryPrev", "boundaryNext"], "隣の境界へ"),
        ...pair(["boundaryPrevChunk", "boundaryNextChunk"], "隣のチャンク境界へ"),
        ...k("boundaryCommit", "確定（チャンク境界は前後を再認識）"),
        ...fixed("Esc", "取消（もう一度で本文へ）"),
        ...k("zoomIn", "拡大"),
        ...k("zoomOut", "縮小"),
        ...k("zoomReset", "拡大率を元に戻す"),
        ...k("loopFromCaret", "発話をくり返し再生 / 停止"),
      ];
    case "find":
      return [
        ...fixed(["Enter", ...bindings.findNext].join(" / "), "次の一致"),
        ...fixed(["Shift+Enter", ...bindings.findPrev].join(" / "), "前の一致"),
        ...fixed("Esc", "閉じて一致を選ぶ"),
        ...k("searchHistory", "一致の一覧"),
      ];
    case "menu":
      return [
        ...fixed("文字を打つ", "絞り込み（無い名前は新しい話者）"),
        ...fixed("↑↓", "選ぶ"),
        ...fixed("Enter", "実行"),
        ...fixed("Del", "提案を却下"),
        ...speakers("話者を割り当て"),
        ...fixed("Esc", "閉じて本文へ"),
      ];
    case "space":
      return SPACE_HINTS.flatMap(([action, label]) => {
        const keys = bindings[action].filter((key) => /^(shift\+)?space\+/i.test(key));
        return keys.length > 0 ? [{ keys: keys.join(" / "), label }] : [];
      });
    case "general":
      return [
        ...k("save", "保存"),
        ...k("undo", "元に戻す"),
        ...k("redo", "やり直す"),
        ...k("loopFromCaret", "発話をくり返し再生 / 停止"),
        ...k("findInText", "本文内を検索"),
        ...k("searchHistory", "検索履歴"),
        ...k("home", "ワークスペース"),
        ...k("openSettings", "設定"),
        ...k("shortcutList", "このキー操作の表示"),
      ];
  }
}
