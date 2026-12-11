/**
 * 設定の置き場所の一覧（UX-17）。設定ごとに範囲（スコープ）と、変える画面を 1 つだけ示す。
 * 同じ設定の入口を 2 つ作らないため、画面を足すときはここも直す（試験で重複を検出する）。
 */
export type SettingScope = "この PC" | "アプリ共通" | "プロジェクト";

export interface SettingPlace {
  name: string;
  scope: SettingScope;
  /** 変える画面と場所。 */
  where: string;
  /** 保存先。 */
  storedIn: string;
}

export const SETTINGS_MAP: readonly SettingPlace[] = [
  {
    name: "認識モード・主言語",
    scope: "アプリ共通",
    where: "編集画面 › 認識設定 › 基本設定",
    storedIn: "アプリ管理 DB",
  },
  {
    name: "英語モデル・話者識別・正文化の既定",
    scope: "アプリ共通",
    where: "編集画面 › 認識設定 › 詳細設定",
    storedIn: "アプリ管理 DB",
  },
  {
    name: "英語モデル・話者識別・正文化の上書き",
    scope: "プロジェクト",
    where: "編集画面 › 認識設定 › 基本設定",
    storedIn: "プロジェクト（.vdoc）",
  },
  {
    name: "追加辞書・既知話者",
    scope: "プロジェクト",
    where: "編集画面 › 認識設定 › 基本設定",
    storedIn: "プロジェクト（.vdoc）",
  },
  {
    name: "ホットワード・用語の候補",
    scope: "アプリ共通",
    where: "編集画面 › 認識設定 › 詳細設定",
    storedIn: "アプリ管理 DB",
  },
  {
    name: "辞書と用語",
    scope: "アプリ共通",
    where: "辞書ライブラリ",
    storedIn: "アプリ管理 DB",
  },
  {
    name: "声紋（話者）",
    scope: "この PC",
    where: "話者ライブラリ",
    storedIn: "声紋ストア（暗号化）",
  },
  {
    name: "音声入力デバイス",
    scope: "アプリ共通",
    where: "設定 › 音声入力デバイス",
    storedIn: "アプリ管理 DB",
  },
  {
    name: "キーボードショートカット",
    scope: "アプリ共通",
    where: "編集画面 › ヘッダーのキーボードボタン",
    storedIn: "アプリ管理 DB",
  },
  {
    name: "認識途中の文字送り",
    scope: "この PC",
    where: "編集画面 › 認識設定 › 表示",
    storedIn: "この PC のブラウザ領域",
  },
  {
    name: "自動保存・バックアップ間隔",
    scope: "アプリ共通",
    where: "ホーム › プロジェクトのバックアップ",
    storedIn: "アプリ管理 DB",
  },
  {
    name: "設定の書き出し・取り込み",
    scope: "アプリ共通",
    where: "設定 › 設定の書き出し・取り込み",
    storedIn: "選んだファイル",
  },
];
