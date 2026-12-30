import type { ShortcutAction } from "./keyboardShortcuts.ts";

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
  { id: "seekBack", text: "戻る", tip: "聞き逃したときに、少し前から聞き直します。", shown: true },
  { id: "togglePlayback", text: "再生", tip: "音声を聞きます。鳴っている所の文字に色が付きます。", shown: true },
  { id: "seekForward", text: "進む", tip: "少し先へ飛ばします。", shown: true },
  { id: "stopPlayback", text: "停止", tip: "再生をやめます。次の再生は、カーソルのある発話の始めからになります。", shown: false },
  { id: "loop", text: "くり返し", tip: "押すと、くり返しを入れたり切ったりします。文字を選ぶと、その範囲をくり返します。", shown: true },
  { id: "rate", text: "速度", tip: "ゆっくり聞き取ったり、速く聞き流したりできます。", shown: true },
  { id: "volume", text: "音量", tip: "このアプリで聞く音の大きさです。", shown: true },
];

/**
 * クイックメニューとサイドメニューに置けるコマンド。置いていないものも、キーか本文の右クリックで使える。
 * 録音中の休止・停止と、文字起こしの停止は、選ばなくても動いている間はいつも出す。
 */
export const MENU_COMMANDS: readonly CommandText<MenuCommandId>[] = [
  { id: "home", text: "ホーム", tip: "最近の文書や、新しく作る画面に移ります。今の文書は開いたままです。" },
  { id: "save", text: "保存", tip: "音声と文字起こしを、1 つのファイル（.vdoc）に保存します。" },
  { id: "saveAs", text: "名前を付けて保存", tip: "別の名前や場所に、新しいファイルとして保存します。" },
  { id: "undo", text: "元に戻す", tip: "直前の操作を取り消します。" },
  { id: "redo", text: "やり直し", tip: "「元に戻す」で取り消した操作を、もう一度行います。" },
  { id: "copyAll", text: "全文コピー", tip: "全文をコピーします。メールや Word に貼り付けられます。" },
  { id: "documentName", text: "文書名", tip: "文書の名前です。押すと、名前を変えられます。" },
  { id: "projectInfo", text: "文書情報", tip: "題名・日時・場所・参加者などを見たり、書き込んだりします。" },
  { id: "saveState", text: "保存ステータス", tip: "保存していない変更があるかを出します。" },
  { id: "findInText", text: "検索", tip: "本文から言葉を探したり、まとめて置き換えたりします。" },
  { id: "exportText", text: "エクスポート", tip: "Word・テキスト・字幕・CSV・音声ファイルにします。インターネットには送りません。" },
  { id: "openSettings", text: "設定", tip: "文字起こし・話者・辞書・表示・キーなどを、使いやすいように変えます。" },
  { id: "copyWithSpeakers", text: "話者つきコピー", tip: "カーソルのある段落か、選んだ発話を、話者名を付けてコピーします。" },
  { id: "copySelection", text: "コピー", tip: "選んだ文字をコピーします。" },
  { id: "pasteText", text: "貼り付け", tip: "カーソルの位置に貼り付けます。" },
  { id: "openProject", text: "開く", tip: "保存した文書（.vdoc）を開きます。" },
  { id: "newProject", text: "新しい文書", tip: "空の文書を作ります。" },
  { id: "newRecording", text: "新しい録音", tip: "新しい文書に録りながら、話した内容を文字にします。" },
  { id: "reserveRecording", text: "録音の予約", tip: "決めた時刻に、自動で録音と文字起こしを始めます。" },
  { id: "importAudio", text: "音声から作成", tip: "音声ファイルを選んで、新しい文書を作ります。" },
  { id: "importVideo", text: "動画から作成", tip: "動画ファイルを選んで、新しい文書を作ります。" },
  { id: "openMiniWindow", text: "ミニ画面", tip: "ほかのアプリの手前に、録音時間と文字を見せる小さな窓を出します。録音中は自動で出ます。" },
  { id: "nextReview", text: "次の要確認", tip: "聞き取りに自信のない所へ、順に移ります。" },
  { id: "editNote", text: "見出し・メモ", tip: "カーソルのある発話に、見出しやメモを付けます。" },
  { id: "toggleProofread", text: "校正済みにする", tip: "カーソルのある発話を校正済みにして、次の未校正へ移ります。校正済みなら外します。" },
  { id: "openDictionaries", text: "辞書の画面", tip: "固有名詞や専門用語を登録する画面に移ります。" },
  { id: "openVoiceprints", text: "声紋の画面", tip: "登録した話者の声を管理する画面に移ります。" },
  { id: "toggleSpeakerNames", text: "話者名の表示", tip: "本文の話者名を、出したり隠したりします。" },
  { id: "focusMode", text: "集中モード", tip: "タイムラインとサイドメニューを隠して、本文だけを大きく表示します。" },
  { id: "toggleTheme", text: "明るさ", tip: "画面の明るさを切り替えます。色合いは設定の「表示」で選べます。" },
  { id: "zoomIn", text: "タイムラインを拡大", tip: "タイムラインの縦の幅を広げます。" },
  { id: "zoomOut", text: "タイムラインを縮小", tip: "タイムラインの縦の幅を縮めます。" },
  { id: "toggleTimelineClock", text: "録音時刻で表示", tip: "タイムラインの目盛りを、録音の始めからの時間と、実際の時刻とで切り替えます。" },
  { id: "shortcutList", text: "キーの一覧", tip: "使えるキーボードのショートカットを一覧で見ます。" },
];

/** サイドメニューの見出し（押すとパネルを開く）。 */
export type SidePanelTab = "projectInfo" | "segment" | "speakers" | "dictionary" | "history";
export type SideItemId = SidePanelTab | Exclude<MenuCommandId, "documentName" | "saveState">;

export const SIDE_PANELS: readonly CommandText<SidePanelTab>[] = [
  { id: "projectInfo", text: "文書情報", tip: "題名・日時・場所・参加者などを見たり、書き込んだりします。" },
  { id: "segment", text: "セグメント情報", tip: "カーソルのある発話の話者・時刻・メモを見たり、直したりします。" },
  { id: "speakers", text: "話者", tip: "話者の名前を変えたり、まとめたり、消したりします。" },
  { id: "dictionary", text: "辞書", tip: "固有名詞や専門用語を、本文を見ながら足します。" },
  { id: "history", text: "履歴", tip: "これまでに直した所を一覧で見ます。" },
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
  { id: "left", text: "左" },
  { id: "center", text: "中央" },
  { id: "right", text: "右" },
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
