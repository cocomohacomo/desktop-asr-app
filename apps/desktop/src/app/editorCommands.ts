import type { ShortcutAction } from "./keyboardShortcuts.ts";

/** 再生のバーの、値や選択を持つコマンド（ショートカットの操作とは別に置く）。 */
export type EditorValue = "loop" | "rate" | "volume";
export type EditorCommandId = ShortcutAction | EditorValue;

/** ボタンを出せる所。 */
export type EditorCommandPlace = "下のバー" | "上部の右";

export interface EditorCommand {
  id: EditorCommandId;
  place: EditorCommandPlace;
  /** ボタンに出す短い名前（設定の一覧でも同じ名前を使う）。 */
  text: string;
  /** 押すと何が起きるか。 */
  tip: string;
  /** はじめから出すか。 */
  shown: boolean;
  /** 上部の「…」のメニューの区切り。無いものは、右のパネルにある。 */
  menu?: 1 | 2 | 3;
}

export const EDITOR_COMMAND_PLACES: readonly EditorCommandPlace[] = ["下のバー", "上部の右"];

/**
 * 出す・隠すを選べるコマンド（並び順）。保存・検索・共有・設定と、右のパネルの見出しはいつもあるので
 * 入れない。どのコマンドも、隠していてもキー・「…」・右クリックのメニューのどれかから使える。
 */
export const EDITOR_COMMANDS: readonly EditorCommand[] = [
  { id: "toggleRecording", place: "下のバー", text: "録音", tip: "録りながら、話した内容を文字にします。", shown: true },
  { id: "startRecognition", place: "下のバー", text: "文字起こし", tip: "開いている音声を最初から最後まで聞き取り、話した内容を文字にします。", shown: true },
  { id: "seekBack", place: "下のバー", text: "戻る", tip: "聞き逃したときに、少し前から聞き直します。", shown: true },
  { id: "togglePlayback", place: "下のバー", text: "再生", tip: "音声を聞きます。鳴っている所の文字に色が付きます。", shown: true },
  { id: "seekForward", place: "下のバー", text: "進む", tip: "少し先へ飛ばします。", shown: true },
  { id: "stopPlayback", place: "下のバー", text: "停止", tip: "再生をやめます。次の再生は、カーソルのある発話の始めからになります。", shown: false },
  { id: "loop", place: "下のバー", text: "くり返し", tip: "同じ所をくり返し聞くかどうかと、その範囲を選びます。", shown: true },
  { id: "rate", place: "下のバー", text: "速度", tip: "ゆっくり聞き取ったり、速く聞き流したりできます。", shown: true },
  { id: "volume", place: "下のバー", text: "音量", tip: "このアプリで聞く音の大きさです。", shown: true },

  { id: "undo", place: "上部の右", text: "元に戻す", tip: "直前の操作を取り消します。", shown: true, menu: 2 },
  { id: "redo", place: "上部の右", text: "やり直し", tip: "「元に戻す」で取り消した操作を、もう一度行います。", shown: true, menu: 2 },
  { id: "home", place: "上部の右", text: "ホーム", tip: "最近の文書や、新しく作る画面に移ります。今の文書は開いたままです。", shown: false, menu: 1 },
  { id: "projectInfo", place: "上部の右", text: "文書の情報", tip: "題名・日時・場所・参加者などを見たり、書き込んだりします。", shown: false, menu: 1 },
  { id: "openMiniWindow", place: "上部の右", text: "ミニ画面", tip: "ほかのアプリの手前に、録音時間と文字を見せる小さな窓を出します。録音中は自動で出ます。", shown: false, menu: 1 },
  { id: "nextReview", place: "上部の右", text: "次の要確認", tip: "聞き取りに自信のない所へ、順に移ります。", shown: false, menu: 2 },
  { id: "editNote", place: "上部の右", text: "見出し・メモ", tip: "カーソルのある発話に、見出しやメモを付けます。", shown: false },
  { id: "toggleProofread", place: "上部の右", text: "校正済みにする", tip: "カーソルのある発話を校正済みにして、次の未校正へ移ります。校正済みなら外します。", shown: false },
  { id: "openDictionaries", place: "上部の右", text: "辞書の画面", tip: "固有名詞や専門用語を登録する画面に移ります。", shown: false, menu: 1 },
  { id: "openVoiceprints", place: "上部の右", text: "声紋の画面", tip: "登録した話者の声を管理する画面に移ります。", shown: false, menu: 1 },
  { id: "toggleSpeakerNames", place: "上部の右", text: "話者名の表示", tip: "本文の話者名を、出したり隠したりします。", shown: false, menu: 3 },
  { id: "focusMode", place: "上部の右", text: "集中モード", tip: "タイムラインと右のパネルを隠して、本文だけを大きく表示します。", shown: false, menu: 3 },
  { id: "toggleTheme", place: "上部の右", text: "明るさ", tip: "画面の明るさを切り替えます。色合いは設定の「表示」で選べます。", shown: false, menu: 3 },
  { id: "zoomIn", place: "上部の右", text: "タイムラインを拡大", tip: "タイムラインの縦の幅を広げます。", shown: false, menu: 3 },
  { id: "zoomOut", place: "上部の右", text: "タイムラインを縮小", tip: "タイムラインの縦の幅を縮めます。", shown: false, menu: 3 },
  { id: "shortcutList", place: "上部の右", text: "キーの一覧", tip: "使えるキーボードのショートカットを一覧で見ます。", shown: false, menu: 3 },
];

/** 既定から変えたコマンドだけを覚える（後から足したコマンドは、その既定で出る）。 */
export type CommandChoices = Partial<Record<EditorCommandId, boolean>>;

/** 保存した値のうち、今あるコマンドで既定と違うものだけを残す。 */
export function parseCommandChoices(value: unknown): CommandChoices {
  if (!value || typeof value !== "object") return {};
  const saved = value as Record<string, unknown>;
  const choices: CommandChoices = {};
  for (const { id, shown } of EDITOR_COMMANDS) {
    const choice = Object.hasOwn(saved, id) ? saved[id] : undefined;
    if (typeof choice === "boolean" && choice !== shown) choices[id] = choice;
  }
  return choices;
}

/** そのコマンドのボタンを出すか。 */
export function commandShown(choices: CommandChoices, id: EditorCommandId): boolean {
  return choices[id] ?? EDITOR_COMMANDS.find((c) => c.id === id)?.shown ?? false;
}
