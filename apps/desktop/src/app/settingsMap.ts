/**
 * 設定の置き場所の一覧（UX-17）。設定ごとに範囲（スコープ）と、変える画面を 1 つだけ示す。
 * 同じ設定の入口を 2 つ作らないため、画面を足すときはここも直す（試験で重複を検出する）。
 */
export type SettingScope = "この PC" | "アプリ共通" | "プロジェクト";

/** 一覧から開く先（C2）。画面側（AppShell・設定画面）が移す。 */
export type SettingTarget =
  | { kind: "asrPane" }
  | { kind: "library"; tab: "voiceprints" | "dictionaries" }
  | { kind: "anchor"; id: string }
  | { kind: "home" }
  | { kind: "editor" };

/** 設定画面の中の節の ID（一覧から移る先）。 */
export const INPUT_DEVICE_ANCHOR = "settings-input-device";
export const SETTINGS_EXPORT_ANCHOR = "settings-export";

export interface SettingPlace {
  name: string;
  scope: SettingScope;
  /** 変える画面と場所。 */
  where: string;
  /** 保存先。 */
  storedIn: string;
  /** 一覧から開く先。 */
  target: SettingTarget;
}

export const SETTINGS_MAP: readonly SettingPlace[] = [
  {
    name: "認識モード・主言語",
    scope: "アプリ共通",
    where: "編集画面 › 設定（歯車） › 認識",
    storedIn: "アプリ管理 DB",
    target: { kind: "asrPane" },
  },
  {
    name: "英語モデル・話者識別・正文化の既定",
    scope: "アプリ共通",
    where: "編集画面 › 設定（歯車） › エンジン（詳細）",
    storedIn: "アプリ管理 DB",
    target: { kind: "asrPane" },
  },
  {
    name: "認識モードの上書き",
    scope: "プロジェクト",
    where: "編集画面 › 設定（歯車） › 認識",
    storedIn: "プロジェクト（.vdoc）",
    target: { kind: "asrPane" },
  },
  {
    name: "英語モデル・話者識別・正文化の上書き",
    scope: "プロジェクト",
    where: "編集画面 › 設定（歯車） › 認識・話者と辞書",
    storedIn: "プロジェクト（.vdoc）",
    target: { kind: "asrPane" },
  },
  {
    name: "追加辞書・既知話者",
    scope: "プロジェクト",
    where: "編集画面 › 設定（歯車） › 話者・辞書",
    storedIn: "プロジェクト（.vdoc）",
    target: { kind: "asrPane" },
  },
  {
    name: "ホットワード・用語の候補",
    scope: "アプリ共通",
    where: "編集画面 › 設定（歯車） › 話者・辞書（詳細）",
    storedIn: "アプリ管理 DB",
    target: { kind: "asrPane" },
  },
  {
    name: "辞書と用語",
    scope: "アプリ共通",
    where: "辞書ライブラリ",
    storedIn: "アプリ管理 DB",
    target: { kind: "library", tab: "dictionaries" },
  },
  {
    name: "声紋（話者）",
    scope: "この PC",
    where: "話者ライブラリ",
    storedIn: "声紋ストア（暗号化）",
    target: { kind: "library", tab: "voiceprints" },
  },
  {
    name: "音声入力デバイス",
    scope: "アプリ共通",
    where: "設定 › 音声入力デバイス",
    storedIn: "アプリ管理 DB",
    target: { kind: "anchor", id: INPUT_DEVICE_ANCHOR },
  },
  {
    name: "キーボードショートカット",
    scope: "アプリ共通",
    where: "編集画面 › ヘッダーのキーボードボタン（Ctrl+/）",
    storedIn: "アプリ管理 DB",
    target: { kind: "editor" },
  },
  {
    name: "認識途中の文字送り",
    scope: "この PC",
    where: "編集画面 › 設定（歯車） › 表示",
    storedIn: "この PC のブラウザ領域",
    target: { kind: "asrPane" },
  },
  {
    name: "本文に話者を表示",
    scope: "この PC",
    where: "編集画面 › コマンドメニュー（Ctrl+Space）",
    storedIn: "この PC のブラウザ領域",
    target: { kind: "editor" },
  },
  {
    name: "タイムラインの拡大率",
    scope: "この PC",
    where: "編集画面 › タイムライン（Ctrl+ホイール・Ctrl+= / Ctrl+-）",
    storedIn: "この PC のブラウザ領域",
    target: { kind: "editor" },
  },
  {
    name: "自動保存・バックアップ間隔",
    scope: "アプリ共通",
    where: "ホーム › プロジェクトのバックアップ",
    storedIn: "アプリ管理 DB",
    target: { kind: "home" },
  },
  {
    name: "設定の書き出し・取り込み",
    scope: "アプリ共通",
    where: "設定 › 設定の書き出し・取り込み",
    storedIn: "選んだファイル",
    target: { kind: "anchor", id: SETTINGS_EXPORT_ANCHOR },
  },
];
