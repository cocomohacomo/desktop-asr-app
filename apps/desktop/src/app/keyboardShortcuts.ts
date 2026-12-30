import type { KeyBinding } from "@desktop-asr/contract";

/**
 * キーボードショートカット（リリース判定 7 / 16.34.1 / UX-11）。
 *
 * - ボタンやメニューだけの操作も含めて、利用者の操作はすべて `SHORTCUT_ACTIONS` に置く（既定のキーが
 *   無いものは空）。文字の入力・カーソルの移動・コピーなど OS 標準の操作だけを固定（`FIXED_SHORTCUTS`）にする。
 * - 操作ごとに効く場所（`ShortcutWhen`）を持つ。同時に効かない場所どうしなら、同じキーを使える。
 * - 変更はコアに `SetKeyBindings` で送り、既定から変えた操作だけを保存する。
 * - OS 標準の操作（コピー・貼り付けなど）と、文字入力を妨げるキー（修飾なしの文字）は割り当てない。
 */

export type ShortcutAction =
  | "save"
  | "undo"
  | "redo"
  | "home"
  | "loopFromCaret"
  | "playFromCaret"
  | "togglePlayback"
  | "cyclePlaybackMode"
  | "seekBack"
  | "seekForward"
  | "setLoopA"
  | "setLoopB"
  | "prevSegmentPlay"
  | "nextSegmentPlay"
  | "chunkStartEarlier"
  | "chunkStartLater"
  | "chunkEndEarlier"
  | "chunkEndLater"
  | "trimBefore"
  | "trimAfter"
  | "cancelTrim"
  | "startRecognition"
  | "recognizeAsChunk"
  | "reRecognizeSelection"
  | "renameSpeaker"
  | "commandMenu"
  | "nextReview"
  | "prevReview"
  | "focusBoundary"
  | "findInText"
  | "findNext"
  | "findPrev"
  | "searchHistory"
  | "openSettings"
  | "shortcutList"
  | "toggleProofread"
  | "nextUnproofed"
  | "prevUnproofed"
  | "editNote"
  | "replaceInText"
  | "copyAll"
  | "slowPlayback"
  | "slower"
  | "faster"
  | "volumeUp"
  | "volumeDown"
  | "toggleTheme"
  | "focusMode"
  | "togglePanel"
  | "backToEditor"
  | "saveAs"
  | "openProject"
  | "newProject"
  | "importAudio"
  | "importVideo"
  | "importBatch"
  | "exportText"
  | "projectInfo"
  | "renameProject"
  | "openBatch"
  | "openVoiceprints"
  | "openDictionaries"
  | "breakParagraph"
  | "splitSpeaker"
  | "mergeSelection"
  | "mergeSegments"
  | "copyWithSpeakers"
  | "applySuggestion"
  | "dismissSuggestion"
  | "changeHistory"
  | "changeHistoryAll"
  | "manageSpeakers"
  | "toggleSpeakerNames"
  | "enrollVoiceprint"
  | "unassignSpeaker"
  | `assignSpeaker${SpeakerDigit}`
  | "newRecording"
  | "reserveRecording"
  | "toggleRecording"
  | "pauseRecording"
  | "openMiniWindow"
  | "stopRecognition"
  | "reRecognizeSegments"
  | "reRecognizeChunks"
  | "cancelReRecognition"
  | "stopPlayback"
  | "loopOff"
  | "loopSegment"
  | "loopRange"
  | "clearLoopPoints"
  | "replaceOne"
  | "replaceAll"
  | "zoomIn"
  | "zoomOut"
  | "zoomReset"
  | "toggleTimelineClock"
  | "bodyLarger"
  | "bodySmaller"
  | BoundaryAction;

/** 話者の割り当て。 */
export type SpeakerAction = "unassignSpeaker" | `assignSpeaker${SpeakerDigit}`;

/** 編集画面のほかでも効き、画面の移動や新規作成をまとめて受け持つ操作。 */
export type AppAction =
  | "home"
  | "backToEditor"
  | "openProject"
  | "newProject"
  | "newRecording"
  | "reserveRecording"
  | "importAudio"
  | "importVideo"
  | "importBatch"
  | "openBatch"
  | "openVoiceprints"
  | "openDictionaries"
  | "openSettings"
  | "toggleTheme";

type SpeakerDigit = 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9;

/** 境界を選んでいるときだけの操作。 */
export type BoundaryAction =
  | "boundaryEarlier"
  | "boundaryLater"
  | "boundaryEarlierFine"
  | "boundaryLaterFine"
  | "boundaryPrev"
  | "boundaryNext"
  | "boundaryPrevChunk"
  | "boundaryNextChunk"
  | "boundaryCommit";

export type ShortcutCategory =
  | "ファイル"
  | "編集"
  | "話者"
  | "再生・認識"
  | "検索"
  | "表示";

/**
 * 操作が効く場所。`app` はどの画面でも、`editor` は編集画面、`text` は本文、`caret` は本文で文字を
 * 選んでいないとき、`range` は選んでいるとき、`boundary` はタイムラインの境界を選んでいるとき。
 */
export type ShortcutWhen = "app" | "editor" | "text" | "caret" | "range" | "boundary";

export const WHEN_LABEL: Record<ShortcutWhen, string> = {
  app: "どの画面でも",
  editor: "編集画面",
  text: "本文",
  caret: "本文・範囲なし",
  range: "本文・範囲選択中",
  boundary: "境界の調整中",
};

/** 2 つの場所の操作が、同時に効くことがあるか。 */
function overlaps(a: ShortcutWhen, b: ShortcutWhen): boolean {
  const wide = (when: ShortcutWhen) => when === "app" || when === "editor";
  if (a === b || wide(a) || wide(b)) return true;
  return a !== "boundary" && b !== "boundary" && (a === "text" || b === "text");
}

export interface ShortcutDefinition {
  action: ShortcutAction;
  label: string;
  category: ShortcutCategory;
  defaults: readonly string[];
  /** 効く場所（無ければ編集画面）。 */
  when?: ShortcutWhen;
}

const SPEAKER_DIGITS: readonly SpeakerDigit[] = [1, 2, 3, 4, 5, 6, 7, 8, 9];

export const SHORTCUT_ACTIONS: readonly ShortcutDefinition[] = [
  { action: "save", label: "保存", category: "ファイル", defaults: ["Ctrl+S"] },
  {
    action: "home",
    label: "ワークスペース",
    category: "ファイル",
    defaults: ["Ctrl+O"],
    when: "app",
  },
  { action: "backToEditor", label: "編集画面に戻る", category: "ファイル", defaults: [], when: "app" },
  { action: "saveAs", label: "名前を付けて保存", category: "ファイル", defaults: [] },
  { action: "openProject", label: "プロジェクトを開く", category: "ファイル", defaults: [], when: "app" },
  { action: "newProject", label: "空のプロジェクトを作る", category: "ファイル", defaults: [], when: "app" },
  { action: "importAudio", label: "音声ファイルから新規作成", category: "ファイル", defaults: [], when: "app" },
  { action: "importVideo", label: "動画ファイルから新規作成", category: "ファイル", defaults: [], when: "app" },
  { action: "importBatch", label: "複数のファイルを一括で文字起こし", category: "ファイル", defaults: [], when: "app" },
  { action: "exportText", label: "エクスポート（テキスト・字幕・Word・CSV・音声）", category: "ファイル", defaults: [] },
  { action: "renameProject", label: "ファイル名を変える", category: "ファイル", defaults: [] },
  { action: "projectInfo", label: "文書情報（題名・作成者・タグなど）", category: "ファイル", defaults: [] },
  {
    action: "breakParagraph",
    label: "改段落（話者はそのまま。入力は自動で確定）",
    category: "編集",
    defaults: ["Enter"],
    when: "text",
  },
  {
    action: "splitSpeaker",
    label: "改段落して後ろを別の話者にする（名前欄で Esc なら取り消し）",
    category: "編集",
    defaults: ["Shift+Enter"],
    when: "caret",
  },
  {
    action: "mergeSelection",
    label: "選択範囲のチャンクと発話を結合",
    category: "編集",
    defaults: ["Shift+Enter"],
    when: "range",
  },
  { action: "mergeSegments", label: "選んだ発話を 1 つに結合（確認あり）", category: "編集", defaults: [] },
  { action: "undo", label: "元に戻す", category: "編集", defaults: ["Ctrl+Z"] },
  {
    action: "redo",
    label: "やり直す",
    category: "編集",
    defaults: ["Ctrl+Y", "Ctrl+Shift+Z"],
  },
  {
    action: "commandMenu",
    label: "コマンドメニュー（提案・話者・発話の操作・再生）",
    category: "編集",
    defaults: ["Ctrl+Space"],
  },
  {
    action: "nextReview",
    label: "次の要確認箇所",
    category: "編集",
    defaults: ["F8"],
  },
  {
    action: "prevReview",
    label: "前の要確認箇所",
    category: "編集",
    defaults: ["Shift+F8"],
  },
  {
    action: "toggleProofread",
    label: "発話を校正済みにして次の未校正へ（校正済みなら外す）",
    category: "編集",
    defaults: ["Ctrl+Enter"],
  },
  {
    action: "nextUnproofed",
    label: "次の未校正の発話",
    category: "編集",
    defaults: ["Ctrl+F8"],
  },
  {
    action: "prevUnproofed",
    label: "前の未校正の発話",
    category: "編集",
    defaults: ["Ctrl+Shift+F8"],
  },
  {
    action: "editNote",
    label: "見出し・メモを付ける",
    category: "編集",
    defaults: ["Alt+N"],
  },
  {
    action: "copyAll",
    label: "全文をコピー（内容は設定のコピーと書き出し）",
    category: "編集",
    defaults: ["Ctrl+Shift+C"],
  },
  { action: "copyWithSpeakers", label: "段落・選んだ発話を話者つきでコピー", category: "編集", defaults: [] },
  { action: "applySuggestion", label: "カーソルに近い提案を適用", category: "編集", defaults: [] },
  { action: "dismissSuggestion", label: "カーソルに近い提案を却下", category: "編集", defaults: [] },
  { action: "changeHistory", label: "この発話の変更履歴", category: "編集", defaults: [] },
  { action: "changeHistoryAll", label: "変更履歴（全体）", category: "編集", defaults: [] },
  {
    action: "renameSpeaker",
    label: "段落の話者名を直す（名前欄）",
    category: "話者",
    defaults: ["F2"],
  },
  ...SPEAKER_DIGITS.map(
    (n): ShortcutDefinition => ({
      action: `assignSpeaker${n}`,
      label: `${n} 番目の話者を割り当て`,
      category: "話者",
      defaults: [`Alt+${n}`],
    }),
  ),
  { action: "unassignSpeaker", label: "話者を未割当にする", category: "話者", defaults: ["Alt+0"] },
  { action: "manageSpeakers", label: "話者の管理（結合・改名・削除）", category: "話者", defaults: [] },
  { action: "toggleSpeakerNames", label: "本文の話者名を出す / 隠す", category: "話者", defaults: [] },
  { action: "enrollVoiceprint", label: "この発話で声紋を登録", category: "話者", defaults: [] },
  { action: "openVoiceprints", label: "話者と声紋のライブラリ", category: "話者", defaults: [], when: "app" },
  {
    action: "loopFromCaret",
    label: "カーソル位置の音から発話（A-B ループ中は A-B）をくり返し再生 / 停止",
    category: "再生・認識",
    defaults: ["Space"],
  },
  {
    action: "playFromCaret",
    label: "カーソル位置の音から続けて再生（くり返さない）/ 停止",
    category: "再生・認識",
    defaults: ["Space+Enter"],
  },
  {
    action: "togglePlayback",
    label: "止めた所から再開 / 一時停止（再開は少し戻す）",
    category: "再生・認識",
    defaults: ["Space+P", "Alt+P"],
  },
  {
    action: "cyclePlaybackMode",
    label: "ループを切り替え（なし ⇔ A-B か発話）",
    category: "再生・認識",
    defaults: ["Space+L", "Alt+L"],
  },
  {
    action: "seekBack",
    label: "3 秒戻る",
    category: "再生・認識",
    defaults: ["Space+←", "Ctrl+["],
  },
  {
    action: "seekForward",
    label: "3 秒進む",
    category: "再生・認識",
    defaults: ["Space+→", "Ctrl+]"],
  },
  {
    action: "setLoopA",
    label: "A-B ループの A を今の位置に置く",
    category: "再生・認識",
    defaults: ["Space+[", "Alt+["],
  },
  {
    action: "setLoopB",
    label: "A-B ループの B を今の位置に置く",
    category: "再生・認識",
    defaults: ["Space+]", "Alt+]"],
  },
  {
    action: "prevSegmentPlay",
    label: "前の発話へ移って再生",
    category: "再生・認識",
    defaults: ["Alt+↑"],
  },
  {
    action: "nextSegmentPlay",
    label: "次の発話へ移って再生",
    category: "再生・認識",
    defaults: ["Alt+↓"],
  },
  {
    action: "chunkStartEarlier",
    label: "チャンクの開始を前へ動かして再認識",
    category: "再生・認識",
    defaults: ["Shift+Space+↑"],
  },
  {
    action: "chunkStartLater",
    label: "チャンクの開始を後ろへ動かして再認識",
    category: "再生・認識",
    defaults: ["Shift+Space+↓"],
  },
  {
    action: "chunkEndEarlier",
    label: "チャンクの終了を前へ動かして再認識",
    category: "再生・認識",
    defaults: ["Space+↑"],
  },
  {
    action: "chunkEndLater",
    label: "チャンクの終了を後ろへ動かして再認識",
    category: "再生・認識",
    defaults: ["Space+↓"],
  },
  {
    action: "slowPlayback",
    label: "聞き直しの速さに切り替え / 1.0× に戻す",
    category: "再生・認識",
    defaults: ["Space+/", "Ctrl+Shift+Space"],
  },
  {
    action: "slower",
    label: "再生を 0.1 倍遅くする",
    category: "再生・認識",
    defaults: ["Space+,"],
  },
  {
    action: "faster",
    label: "再生を 0.1 倍速くする",
    category: "再生・認識",
    defaults: ["Space+."],
  },
  {
    action: "volumeUp",
    label: "音量を 5% 上げる",
    category: "再生・認識",
    defaults: ["Space+PageUp"],
  },
  {
    action: "volumeDown",
    label: "音量を 5% 下げる",
    category: "再生・認識",
    defaults: ["Space+PageDown"],
  },
  {
    action: "focusBoundary",
    label: "境界を調整（近くのチャンク境界を選ぶ）",
    category: "再生・認識",
    defaults: ["Alt+B"],
  },
  {
    action: "recognizeAsChunk",
    label: "選択範囲を1つのチャンクに切り出して再認識",
    category: "再生・認識",
    defaults: ["Alt+R"],
  },
  {
    action: "reRecognizeSelection",
    label: "選んだ文字を再認識（複数のチャンクなら丸ごと1つに結合）",
    category: "再生・認識",
    defaults: [],
  },
  {
    action: "startRecognition",
    label: "文字起こし開始",
    category: "再生・認識",
    defaults: ["Ctrl+Shift+R"],
  },
  { action: "stopRecognition", label: "文字起こしを停止", category: "再生・認識", defaults: [] },
  { action: "reRecognizeSegments", label: "この発話（選んだ発話）を再認識", category: "再生・認識", defaults: [] },
  {
    action: "reRecognizeChunks",
    label: "区間ごと再認識（前後の区間を文脈に）",
    category: "再生・認識",
    defaults: [],
  },
  { action: "trimBefore", label: "カーソルより前の音声を切り取る", category: "再生・認識", defaults: [] },
  { action: "trimAfter", label: "カーソルより後ろの音声を切り取る", category: "再生・認識", defaults: [] },
  { action: "cancelTrim", label: "音声の切り取りをやめる", category: "再生・認識", defaults: [] },
  { action: "cancelReRecognition", label: "再認識を取り消す", category: "再生・認識", defaults: [] },
  { action: "newRecording", label: "新しい文書で録音を始める", category: "再生・認識", defaults: [], when: "app" },
  { action: "reserveRecording", label: "録音を予約する", category: "再生・認識", defaults: [], when: "app" },
  { action: "toggleRecording", label: "録音を始める / 止める", category: "再生・認識", defaults: [] },
  { action: "pauseRecording", label: "録音を一時停止 / 再開", category: "再生・認識", defaults: [] },
  { action: "openMiniWindow", label: "録音のミニウィンドウを開く", category: "再生・認識", defaults: [] },
  { action: "stopPlayback", label: "再生を停止（位置を戻す）", category: "再生・認識", defaults: [] },
  { action: "loopOff", label: "ループなしにする", category: "再生・認識", defaults: [] },
  { action: "loopSegment", label: "発話ループにする", category: "再生・認識", defaults: [] },
  { action: "loopRange", label: "A-B ループにする", category: "再生・認識", defaults: [] },
  { action: "clearLoopPoints", label: "A・B を消す", category: "再生・認識", defaults: [] },
  ...(
    [
      ["boundaryEarlier", "境界を前へ動かす", ["↑"]],
      ["boundaryLater", "境界を後ろへ動かす", ["↓"]],
      ["boundaryEarlierFine", "境界を 10 ms 前へ動かす", ["Shift+↑"]],
      ["boundaryLaterFine", "境界を 10 ms 後ろへ動かす", ["Shift+↓"]],
      ["boundaryPrev", "前の境界へ", ["←", "Shift+Tab"]],
      ["boundaryNext", "次の境界へ", ["→", "Tab"]],
      ["boundaryPrevChunk", "前のチャンク境界へ", ["Shift+←"]],
      ["boundaryNextChunk", "次のチャンク境界へ", ["Shift+→"]],
      ["boundaryCommit", "境界を確定して前後を再認識", ["Enter"]],
    ] as const
  ).map(
    ([action, label, defaults]): ShortcutDefinition => ({
      action,
      label,
      category: "再生・認識",
      defaults,
      when: "boundary",
    }),
  ),
  {
    action: "findInText",
    label: "本文内を検索",
    category: "検索",
    defaults: ["Ctrl+F"],
  },
  {
    action: "replaceInText",
    label: "本文内を置換",
    category: "検索",
    defaults: ["Ctrl+H"],
  },
  { action: "findNext", label: "次を検索", category: "検索", defaults: ["F3"] },
  {
    action: "findPrev",
    label: "前を検索",
    category: "検索",
    defaults: ["Shift+F3"],
  },
  {
    action: "searchHistory",
    label: "検索の一致を一覧",
    category: "検索",
    defaults: ["Ctrl+Shift+F"],
  },
  { action: "replaceOne", label: "いまの一致を置換して次へ", category: "検索", defaults: [] },
  { action: "replaceAll", label: "すべて置換", category: "検索", defaults: [] },
  {
    action: "openSettings",
    label: "設定",
    category: "表示",
    defaults: ["Ctrl+,"],
    when: "app",
  },
  {
    action: "shortcutList",
    label: "ショートカット一覧",
    category: "表示",
    defaults: ["Ctrl+/"],
  },
  {
    action: "toggleTheme",
    label: "ライト / ダークを切り替え",
    category: "表示",
    defaults: ["Ctrl+Shift+L"],
    when: "app",
  },
  {
    action: "focusMode",
    label: "集中モード（本文だけにする）",
    category: "表示",
    defaults: ["Ctrl+Shift+M"],
  },
  {
    action: "togglePanel",
    label: "サイドメニューのパネルを開く / 閉じる",
    category: "表示",
    defaults: ["Ctrl+B"],
  },
  {
    action: "zoomIn",
    label: "タイムラインを拡大",
    category: "表示",
    defaults: ["Ctrl+=", "Ctrl+;", "Ctrl++", "Ctrl+Shift++"],
  },
  { action: "zoomOut", label: "タイムラインを縮小", category: "表示", defaults: ["Ctrl+-"] },
  { action: "zoomReset", label: "タイムラインの拡大率を元に戻す", category: "表示", defaults: ["Ctrl+0"] },
  { action: "toggleTimelineClock", label: "タイムラインを録音時間 / 録音時刻で切り替え", category: "表示", defaults: [] },
  { action: "bodyLarger", label: "本文の文字を大きくする", category: "表示", defaults: [] },
  { action: "bodySmaller", label: "本文の文字を小さくする", category: "表示", defaults: [] },
  { action: "openDictionaries", label: "辞書のライブラリ", category: "表示", defaults: [], when: "app" },
  { action: "openBatch", label: "一括処理の画面", category: "表示", defaults: [], when: "app" },
];

/** 変更できないキー（文字の入力・カーソルの移動・OS 標準の操作）。 */
export const FIXED_SHORTCUTS: readonly {
  keys: string;
  label: string;
  category: ShortcutCategory;
}[] = [
  { keys: "↑↓←→ / Home / End / PageUp / PageDown", label: "カーソルの移動（Ctrl で語・文書の端、Shift で選択）", category: "編集" },
  { keys: "Ctrl+C / Ctrl+X / Ctrl+V", label: "コピー / 切り取り / 貼り付け", category: "編集" },
  { keys: "Ctrl+A（本文）", label: "本文の全文を選択", category: "編集" },
  { keys: "Shift+Space（本文）", label: "空白を入力する", category: "編集" },
  {
    keys: "Backspace（段落の先頭）/ Delete（末尾）",
    label: "前後の段落とつなげる（話者は前側）",
    category: "編集",
  },
  {
    keys: "Esc",
    label: "発話をまたぐ選択を解除 / 境界の調整を取消 / メニュー・検索バーを閉じる（入力は消えない）",
    category: "編集",
  },
  {
    keys: "↑↓ / Enter / Tab / Esc（名前欄）",
    label: "候補を選ぶ / 確定 / 候補で補って確定 / 取消",
    category: "話者",
  },
  {
    keys: "Enter / Shift+Enter / Ctrl+Enter（検索バー）",
    label: "次の一致（置換欄では置換）/ 前の一致 / すべて置換",
    category: "検索",
  },
  { keys: "Tab", label: "フォーカス移動", category: "表示" },
  { keys: "Ctrl+ホイール", label: "タイムラインの拡大 / 縮小", category: "表示" },
];

/** OS・ブラウザの標準操作として残すキー。 */
const RESERVED: Record<string, string> = {
  "ctrl+c": "コピー",
  "ctrl+v": "貼り付け",
  "ctrl+x": "切り取り",
  "ctrl+a": "すべて選択",
  "ctrl+p": "印刷",
  "ctrl+w": "ウィンドウを閉じる",
  "ctrl+q": "終了",
  "alt+f4": "ウィンドウを閉じる",
  "alt+tab": "ウィンドウの切り替え",
  enter: "改段落",
  escape: "取り消し",
  tab: "フォーカス移動",
  "shift+tab": "フォーカス移動",
  "shift+space": "空白の入力",
  "ctrl+insert": "コピー",
  "shift+insert": "貼り付け",
  "shift+delete": "切り取り",
};

/** 文字の編集とカーソルの移動に使うキー。Ctrl・Alt と組み合わせないと、操作には割り当てられない。 */
const EDIT_KEYS = new Set([
  "↑", "↓", "←", "→", "home", "end", "pageup", "pagedown", "backspace", "delete", "insert", "enter",
]);
/** Ctrl（と Shift）と組み合わせても、カーソルの移動・語の削除に使うキー。 */
const CTRL_EDIT_KEYS = new Set(["←", "→", "home", "end", "backspace", "delete"]);

export type Bindings = Record<ShortcutAction, string[]>;

type KeyEventLike = Pick<
  KeyboardEvent,
  "key" | "ctrlKey" | "metaKey" | "shiftKey" | "altKey"
> & { code?: string };

const KEY_NAMES: Record<string, string> = {
  " ": "Space",
  arrowup: "↑",
  arrowdown: "↓",
  arrowleft: "←",
  arrowright: "→",
  escape: "Escape",
  enter: "Enter",
  tab: "Tab",
  backspace: "Backspace",
  delete: "Delete",
  home: "Home",
  end: "End",
  pageup: "PageUp",
  pagedown: "PageDown",
};

/** キー操作の表記（`Ctrl+Shift+R` など）。修飾キーだけのときは `null`。Mac の ⌘ は Ctrl と同じ扱い。 */
export function comboFromEvent(event: KeyEventLike): string | null {
  const raw = event.key;
  if (
    [
      "Control",
      "Shift",
      "Alt",
      "Meta",
      "OS",
      "Process",
      "Dead",
      "Unidentified",
    ].includes(raw)
  ) {
    return null;
  }
  // Alt+文字は配列や OS で別の文字になる（Mac の Option など）ので、物理キーで読む。
  const physical =
    event.altKey && event.code
      ? /^Key([A-Z])$/.exec(event.code)?.[1] ??
        /^Digit([0-9])$/.exec(event.code)?.[1]
      : undefined;
  const lower = raw.toLowerCase();
  const name =
    physical ??
    KEY_NAMES[lower] ??
    (raw.length === 1 ? raw.toUpperCase() : raw);
  const parts: string[] = [];
  if (event.ctrlKey || event.metaKey) parts.push("Ctrl");
  if (event.altKey) parts.push("Alt");
  if (event.shiftKey) parts.push("Shift");
  parts.push(name);
  return parts.join("+");
}

const norm = (combo: string) => combo.trim().toLowerCase();

const DEFINITIONS = new Map(SHORTCUT_ACTIONS.map((def) => [def.action, def] as const));

/** 操作が効く場所。 */
export function whenOf(action: ShortcutAction): ShortcutWhen {
  return DEFINITIONS.get(action)?.when ?? "editor";
}

/**
 * 既定に、保存した変更を重ねる。知らない操作の変更は無視する。
 * 後から増えた操作の既定のキーを、利用者が別の操作に割り当てていれば、利用者の割り当てを残す。
 */
export function resolveBindings(
  overrides: readonly KeyBinding[] = [],
): Bindings {
  const out = {} as Bindings;
  for (const def of SHORTCUT_ACTIONS) out[def.action] = [...def.defaults];
  for (const o of overrides) {
    if (o.action in out) out[o.action as ShortcutAction] = [...o.keys];
  }
  // 取り込んだファイルに固定のキー（コピー・文字の入力など）があっても、割り当てない。
  for (const o of overrides) {
    if (!(o.action in out)) continue;
    const action = o.action as ShortcutAction;
    out[action] = out[action].filter((key) => {
      const problem = bindingProblem(out, action, key);
      return !problem || Boolean(problem.taken);
    });
  }
  const changed = new Set(overrides.map((o) => o.action));
  for (const def of SHORTCUT_ACTIONS) {
    if (changed.size === 0) break;
    if (changed.has(def.action)) continue;
    out[def.action] = out[def.action].filter(
      (key) => !bindingProblem(out, def.action, key)?.taken?.some((other) => changed.has(other)),
    );
  }
  return out;
}

/** 既定と違う操作だけを、保存する形にする。 */
export function overridesFrom(bindings: Bindings): KeyBinding[] {
  return SHORTCUT_ACTIONS.filter(
    (def) =>
      bindings[def.action].length !== def.defaults.length ||
      bindings[def.action].some(
        (k, i) => norm(k) !== norm(def.defaults[i] ?? ""),
      ),
  ).map((def) => ({ action: def.action, keys: [...bindings[def.action]] }));
}

/** キーを割り当てられない理由。`taken` は、そのキーを使っている操作（付け替えればよい）。 */
export interface BindingProblem {
  message: string;
  taken?: ShortcutAction[];
}

/**
 * キーを `action` に割り当てられない理由（無ければ `null`）。OS 標準・文字入力・他の操作との競合を見る。
 */
export function bindingProblem(
  bindings: Bindings,
  action: ShortcutAction,
  combo: string,
): BindingProblem | null {
  const key = norm(combo);
  const when = whenOf(action);
  const inText = when === "text" || when === "caret" || when === "range";
  const usual = DEFINITIONS.get(action)?.defaults.some((k) => norm(k) === key) ?? false;
  const reserved = RESERVED[key];
  // 改段落・境界の確定は Enter を使える。既定のキーには、いつでも戻せる。
  if (reserved && !usual && !(key === "enter" && (inText || when === "boundary"))) {
    return { message: `${combo} は「${reserved}」に使うため割り当てられません。` };
  }
  const parts = key.endsWith("++") ? [...key.slice(0, -2).split("+"), "+"] : key.split("+");
  const space = /^(shift\+)?space(\+|$)/.test(key);
  if (space && (inText || when === "boundary")) {
    return { message: "この操作には Space の組み合わせを使えません（Space は再生などの操作に使います）。" };
  }
  const ctrl = parts.includes("ctrl");
  const base = parts[parts.length - 1] ?? "";
  if (!usual && when !== "boundary" && !space && !parts.includes("alt")) {
    if (EDIT_KEYS.has(base) && !(inText && base === "enter") && (!ctrl || CTRL_EDIT_KEYS.has(base))) {
      return { message: `${combo} は文字の編集とカーソルの移動に使うため割り当てられません。` };
    }
    if (!ctrl && base.length === 1) {
      return {
        message: `${combo} は文字の入力に使うため、Ctrl・Alt・Space のどれかと組み合わせてください。`,
      };
    }
  }
  const taken = SHORTCUT_ACTIONS.filter(
    (def) =>
      def.action !== action &&
      overlaps(when, def.when ?? "editor") &&
      bindings[def.action].some((k) => norm(k) === key),
  );
  if (taken.length === 0) return null;
  return {
    message: `${combo} は${taken.map((def) => `「${def.label}」`).join("")}に割り当て済みです。`,
    taken: taken.map((def) => def.action),
  };
}

/** `combo` を `action` に割り当てる。`add` なら足し、そうでなければ置き換える。`taken` からは外す。 */
export function assignKey(
  bindings: Bindings,
  action: ShortcutAction,
  combo: string,
  add: boolean,
  taken: readonly ShortcutAction[] = [],
): Bindings {
  const key = norm(combo);
  const next = { ...bindings };
  for (const other of taken) next[other] = next[other].filter((k) => norm(k) !== key);
  const current = add ? bindings[action].filter((k) => norm(k) !== key) : [];
  next[action] = [...current, combo];
  return next;
}

/** 保存した割り当てで、同時に効く別の操作と重なっているキー。 */
export function clashingKeys(bindings: Bindings, action: ShortcutAction): string[] {
  return bindings[action].filter((key) => bindingProblem(bindings, action, key)?.taken);
}

/**
 * グローバルな操作。Space / ペイン固有キーの抑止は呼び出し側で行う。
 * 16.22.5: 本文入力中は文字入力を妨げない。
 */
export function shortcutActionFromEvent(
  event: KeyEventLike,
  bindings: Bindings = resolveBindings(),
  places: readonly ShortcutWhen[] = ANYWHERE,
): ShortcutAction | "none" {
  return shortcutActionOf(comboFromEvent(event), bindings, places);
}

/** 話者の割り当ての番号（1〜9、0 は未割当）。それ以外の操作なら null。 */
export function speakerNumber(action: SpeakerAction): number;
export function speakerNumber(action: ShortcutAction): number | null;
export function speakerNumber(action: ShortcutAction): number | null {
  if (action === "unassignSpeaker") return 0;
  const digit = /^assignSpeaker([1-9])$/.exec(action)?.[1];
  return digit === undefined ? null : Number(digit);
}

/** `no` 番目の話者（0 は未割当）を割り当てるキー。無ければ undefined。 */
export function speakerKey(bindings: Bindings, no: number): string | undefined {
  if (no === 0) return bindings.unassignSpeaker[0];
  return SPEAKER_DIGITS.includes(no as SpeakerDigit)
    ? bindings[`assignSpeaker${no as SpeakerDigit}`][0]
    : undefined;
}

/** 話者の割り当てのキーをまとめた表記（既定なら `Alt+1〜9 / Alt+0`）。無ければ空。 */
export function speakerKeysLabel(bindings: Bindings): string {
  const usual = SPEAKER_DIGITS.every((n) => norm(speakerKey(bindings, n) ?? "") === `alt+${n}`);
  const keys = usual ? ["Alt+1〜9"] : SPEAKER_DIGITS.map((n) => speakerKey(bindings, n));
  return [...keys, speakerKey(bindings, 0)].filter(Boolean).join(" / ");
}

/** 編集画面のどこでも効く場所。 */
const ANYWHERE: readonly ShortcutWhen[] = ["app", "editor"];
/** キーから操作を引く表（割り当てが変わるまで使い回す）。 */
const tables = new WeakMap<Bindings, Map<string, ShortcutDefinition[]>>();

function tableOf(bindings: Bindings): Map<string, ShortcutDefinition[]> {
  let table = tables.get(bindings);
  if (!table) {
    table = new Map();
    for (const def of SHORTCUT_ACTIONS) {
      for (const key of bindings[def.action]) {
        const at = norm(key);
        table.set(at, [...(table.get(at) ?? []), def]);
      }
    }
    tables.set(bindings, table);
  }
  return table;
}

/** キーの表記（`Ctrl+S`・`Space+L` など）に割り当てた、その場所で効く操作。 */
export function shortcutActionOf(
  combo: string | null,
  bindings: Bindings,
  places: readonly ShortcutWhen[] = ANYWHERE,
): ShortcutAction | "none" {
  if (!combo) return "none";
  const found = tableOf(bindings).get(norm(combo));
  return found?.find((def) => places.includes(def.when ?? "editor"))?.action ?? "none";
}

/** 操作の表示用のキー（無ければ「なし」）。 */
export function keysLabel(bindings: Bindings, action: ShortcutAction): string {
  const keys = bindings[action];
  return keys.length === 0 ? "なし" : keys.join(" / ");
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

/**
 * 本文（発話）の上で、未確定の入力が無い。
 * このときの Ctrl+Z / Ctrl+Y はブラウザ標準の取り消しではなく文書の履歴に渡す。
 */
export function isCleanSegmentTarget(target: EventTarget | null): boolean {
  const el = target as { closest?: (s: string) => Element | null } | null;
  if (!el || typeof el.closest !== "function") return false;
  const segment = el.closest("[data-segment]");
  return Boolean(segment && !segment.hasAttribute("data-dirty"));
}

/** 本文で打った文字を、ブラウザの取り消しで戻した直後か（SegmentText が付ける印）。 */
export function isRedoableTarget(target: EventTarget | null): boolean {
  const el = target as { closest?: (s: string) => Element | null } | null;
  return Boolean(el?.closest?.("[data-redoable]"));
}

const BROWSER_KEYS = new Set([
  "f5", "ctrl+f5", "shift+f5", "ctrl+r", "ctrl+shift+r", "ctrl+f", "f3", "shift+f3", "ctrl+g",
  "ctrl+shift+g", "ctrl+p", "ctrl+u", "ctrl+j", "f7", "alt+←", "alt+→",
  "ctrl+=", "ctrl+;", "ctrl++", "ctrl+shift++", "ctrl+-", "ctrl+0",
]);

/** ブラウザの部品が自分の機能に使うキー（読み込み直し・印刷・ページ内検索など）。アプリでは止める。 */
export function isBrowserKey(event: KeyEventLike): boolean {
  const combo = comboFromEvent(event);
  return combo !== null && BROWSER_KEYS.has(norm(combo));
}

/** 押し続けている間、くり返してよい操作。 */
export const REPEATABLE: ReadonlySet<ShortcutAction> = new Set([
  "chunkStartEarlier", "chunkStartLater", "chunkEndEarlier", "chunkEndLater",
  "seekBack", "seekForward", "slower", "faster", "volumeUp", "volumeDown", "zoomIn", "zoomOut",
  "bodyLarger", "bodySmaller",
]);

/** 入力中でも効かせてよい組み合わせ（Ctrl・Alt 付き、またはファンクションキー）。 */
export function isCommandCombo(event: KeyEventLike): boolean {
  return (
    event.ctrlKey ||
    event.metaKey ||
    event.altKey ||
    /^F([1-9]|1[0-9]|2[0-4])$/.test(event.key)
  );
}
