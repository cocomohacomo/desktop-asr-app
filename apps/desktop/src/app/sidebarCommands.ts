import type { ShortcutAction } from "./keyboardShortcuts.ts";

/** 左のサイドバーの、値や選択を持つコマンド（ショートカットの操作とは別に置く）。 */
export type SidebarValue = "loop" | "rate" | "volume";
export type SidebarCommandId = ShortcutAction | SidebarValue;

export type SidebarGroup = "文書" | "録音と文字起こし" | "再生" | "編集" | "話者" | "表示";

export interface SidebarCommand {
  id: SidebarCommandId;
  group: SidebarGroup;
  /** ボタンに出す短い名前（設定の一覧でも同じ名前を使う）。 */
  text: string;
  /** 押すと何が起きるか。 */
  tip: string;
  /** はじめから出すか。 */
  shown: boolean;
}

export const SIDEBAR_GROUPS: readonly SidebarGroup[] = [
  "文書",
  "録音と文字起こし",
  "再生",
  "編集",
  "話者",
  "表示",
];

/**
 * サイドバーに出せるコマンド（並び順）。保存・検索・共有は上部に、設定はサイドバーの下に
 * いつもあるので入れない。どのコマンドも、隠していてもキーや右クリックのメニューから使える。
 */
export const SIDEBAR_COMMANDS: readonly SidebarCommand[] = [
  { id: "home", group: "文書", text: "ホーム", tip: "最近の文書や、新しく作る画面に移ります。今の文書は開いたままです。", shown: true },
  { id: "projectInfo", group: "文書", text: "文書の情報", tip: "題名・日時・場所・参加者などを見たり、書き込んだりします。", shown: true },
  { id: "changeHistoryAll", group: "文書", text: "変更履歴", tip: "これまでに直した所を一覧で見ます。", shown: false },
  { id: "openDictionaries", group: "文書", text: "辞書", tip: "固有名詞や専門用語を登録する画面に移ります。", shown: false },

  { id: "toggleRecording", group: "録音と文字起こし", text: "録音", tip: "録りながら、話した内容を文字にします。", shown: true },
  { id: "startRecognition", group: "録音と文字起こし", text: "文字起こし", tip: "開いている音声を最初から最後まで聞き取り、話した内容を文字にします。", shown: true },
  { id: "openMiniWindow", group: "録音と文字起こし", text: "ミニ画面", tip: "ほかのアプリの手前に、録音時間と文字を見せる小さな窓を出します。録音中は自動で出ます。", shown: true },

  { id: "seekBack", group: "再生", text: "戻る", tip: "聞き逃したときに、少し前から聞き直します。", shown: true },
  { id: "togglePlayback", group: "再生", text: "再生", tip: "音声を聞きます。鳴っている所の文字に色が付きます。", shown: true },
  { id: "seekForward", group: "再生", text: "進む", tip: "少し先へ飛ばします。", shown: true },
  { id: "stopPlayback", group: "再生", text: "停止", tip: "再生をやめます。", shown: true },
  { id: "loop", group: "再生", text: "くり返し", tip: "同じ所をくり返し聞くかどうかと、その範囲を選びます。", shown: true },
  { id: "rate", group: "再生", text: "速度", tip: "ゆっくり聞き取ったり、速く聞き流したりできます。", shown: true },
  { id: "volume", group: "再生", text: "音量", tip: "このアプリで聞く音の大きさです。", shown: true },

  { id: "undo", group: "編集", text: "元に戻す", tip: "直前の操作を取り消します。", shown: true },
  { id: "redo", group: "編集", text: "やり直し", tip: "「元に戻す」で取り消した操作を、もう一度行います。", shown: true },
  { id: "editNote", group: "編集", text: "見出し・メモ", tip: "カーソルのある発話に、見出しやメモを付けます。", shown: false },
  { id: "toggleProofread", group: "編集", text: "校正済みにする", tip: "カーソルのある発話を校正済みにして、次の未校正へ移ります。校正済みなら外します。", shown: false },
  { id: "nextReview", group: "編集", text: "次の要確認", tip: "聞き取りに自信のない所へ、順に移ります。", shown: false },

  { id: "manageSpeakers", group: "話者", text: "話者の管理", tip: "話者の名前を変えたり、まとめたり、消したりします。", shown: false },
  { id: "toggleSpeakerNames", group: "話者", text: "話者名の表示", tip: "本文の話者名を、出したり隠したりします。", shown: false },
  { id: "openVoiceprints", group: "話者", text: "声紋", tip: "登録した話者の声を管理する画面に移ります。", shown: false },

  { id: "focusMode", group: "表示", text: "集中モード", tip: "タイムラインを隠して、本文だけを大きく表示します。", shown: true },
  { id: "toggleTheme", group: "表示", text: "明るさ", tip: "画面の明るさを切り替えます。色合いは設定の「表示」で選べます。", shown: true },
  { id: "shortcutList", group: "表示", text: "キーの一覧", tip: "使えるキーボードのショートカットを一覧で見ます。", shown: true },
  { id: "zoomIn", group: "表示", text: "タイムライン拡大", tip: "タイムラインの縦の幅を広げます。", shown: false },
  { id: "zoomOut", group: "表示", text: "タイムライン縮小", tip: "タイムラインの縦の幅を縮めます。", shown: false },
];

/** 既定から変えたコマンドだけを覚える（後から足したコマンドは、その既定で出る）。 */
export type SidebarChoices = Partial<Record<SidebarCommandId, boolean>>;

/** 保存した値のうち、今あるコマンドで既定と違うものだけを残す。 */
export function parseSidebarChoices(value: unknown): SidebarChoices {
  if (!value || typeof value !== "object") return {};
  const saved = value as Record<string, unknown>;
  const choices: SidebarChoices = {};
  for (const { id, shown } of SIDEBAR_COMMANDS) {
    const choice = Object.hasOwn(saved, id) ? saved[id] : undefined;
    if (typeof choice === "boolean" && choice !== shown) choices[id] = choice;
  }
  return choices;
}

/** そのコマンドをサイドバーに出すか。 */
export function sidebarShows(choices: SidebarChoices, id: SidebarCommandId): boolean {
  return choices[id] ?? SIDEBAR_COMMANDS.find((c) => c.id === id)?.shown ?? false;
}
