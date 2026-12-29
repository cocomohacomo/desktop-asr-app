// ★契約境界（UI担当・コア担当の共同所有。変更はレビュー必須）
// docs/implementation-code-plan.md §4.1
import type {
  Command,
  CommandResult,
  CoreEvent,
  StreamEvent,
} from "@desktop-asr/contract";

export type Unsubscribe = () => void;

/** OS のダイアログで選ぶものの種類。 */
export type PathKind =
  | "openProject"
  | "importAudio"
  | "importVideo"
  | "importMedia"
  | "relocateAudio"
  | "batchAudio"
  | "batchOutput"
  | "saveProject"
  | "exportSettings"
  | "importSettings"
  | "exportKeyBindings"
  | "importKeyBindings"
  | "exportFile";

/** フォルダの中の 1 項目（アプリのファイル選択ウィンドウで並べる）。 */
export interface DirEntry {
  name: string;
  kind: "file" | "dir";
  /** バイト数（ファイルだけ）。 */
  size?: number;
  /** 更新日時（ISO 8601）。 */
  modified?: string;
}

/** 「このアプリについて」で見せるライセンス文書（W3-3）。 */
export interface NoticeFile {
  /** `readNotice` に渡す識別子。 */
  id: string;
  /** `app`: アプリと依存、`asr`: 音声認識一式。 */
  group: "app" | "asr";
  name: string;
}

/** 「このアプリについて」（W3-2）。 */
export interface AppInfo {
  version: string;
  /** 読み込めた音声認識ライブラリの版。使えなければ `null`。 */
  asrVersion: string | null;
  /** 音声認識を使えない理由。使えるなら `null`。 */
  asrProblem: string | null;
  notices: NoticeFile[];
}

/** タスクバー（最小化しても見える題とボタンの進み具合）の状態。 */
export interface TaskbarStatus {
  /** 題の頭に付ける状態（例「● 録音中 01:23」）。`null` ならアプリ名だけに戻す。 */
  label: string | null;
  /** 最小化しているときの題に出す状態（「VDoc - 録音中 01:23」の後ろ）。 */
  minimizedLabel: string;
  progress: "none" | "normal" | "indeterminate" | "paused" | "recording";
  /** 0〜100（`normal`・`paused` のとき）。 */
  value?: number;
}

/** 画面が描くタイトルバーから行う、主のウィンドウの操作。 */
export interface WindowFrame {
  system: "windows" | "linux";
  /** 押している間、ウィンドウを動かす。 */
  drag(): void;
  minimize(): void;
  /** 最大化と元の大きさを切り替える。 */
  toggleMaximize(): void;
  /** OS の × と同じ（確認は `onCloseRequested` が受ける）。 */
  close(): void;
  /** 最大化しているかを、今の分から知らせる。 */
  onMaximized(handler: (maximized: boolean) => void): Unsubscribe;
}

/** UI からコアへの窓口。本番は Tauri、開発・Storybook は Mock を使う。 */
export interface Backend {
  /** 実装の種類（表示・デバッグ用）。 */
  readonly kind: "tauri" | "mock";
  /** コアの契約バージョン。UI の `CONTRACT_VERSION` と一致しなければ起動時に警告する。 */
  contractVersion(): Promise<string>;
  /**
   * ユーザー操作。結果は受理/拒否（理由コード付き）のみ。
   * 状態の変化は `subscribe` のイベントで届く（UIが結果データを組み立てない）。
   */
  invoke(command: Command): Promise<CommandResult>;
  /**
   * 文書・状態イベント（順序保証あり）。購読直後に `DocumentSnapshot` が届く。
   * `DocumentPatch` を適用できない（版の欠番）ときは `GetDocumentSnapshot` で再同期する。
   */
  subscribe(handler: (event: CoreEvent) => void): Unsubscribe;
  /** 高頻度ストリーム（再生位置・入力レベル・録音境界）。間引いてよい。 */
  subscribeStream(handler: (event: StreamEvent) => void): Unsubscribe;
  /**
   * OS の標準のダイアログでファイル・フォルダを選ぶ（本番だけ）。選ばなければ `null`。
   * 無い（Mock）・`undefined` を返す（試験でダイアログを出さない設定）ときは、UI がパスの入力欄で聞く。
   */
  choosePaths?(
    kind: PathKind,
    suggested?: string,
  ): Promise<string[] | null | undefined>;
  /**
   * ウィンドウへファイルを落としたときに、そのパスを知らせる（本番だけ）。
   * 無い（Mock）ときは、UI が DOM のドロップからファイル名を拾う。
   */
  onFileDrop?(handler: (paths: string[]) => void): Unsubscribe;
  /** 版・音声認識の状態・ライセンス文書の一覧。無ければ「このアプリについて」を出さない。 */
  appInfo?(): Promise<AppInfo>;
  /** ライセンス文書の本文。 */
  readNotice?(id: string): Promise<string>;
  /** パスにファイルが既にあるか（上書きの事前確認用）。無いときは確認しない。 */
  pathExists?(path: string): Promise<boolean>;
  /** フォルダにファイルを作れるか。無いときは UI が書けるものとして扱う。 */
  directoryWritable?(path: string): Promise<boolean>;
  /** 権限不足のときの一時フォルダ。 */
  tempDir?(): Promise<string>;
  /**
   * アプリのファイル選択ウィンドウ用: よく使う場所と、フォルダの中身。
   * OS のダイアログを使う本番では無くてよい（無ければパスの入力だけにする）。
   */
  fileRoots?(): Promise<{ label: string; path: string }[]>;
  listDirectory?(path: string): Promise<DirEntry[] | null>;
  /**
   * 書き出したファイルを保存する（文字起こしの書き出し）。無ければ UI がブラウザの保存（ダウンロード）にする。
   */
  writeFile?(path: string, data: Uint8Array): Promise<void>;
  /** 音声を AAC で書き出せるか（OS の変換を使うので Windows だけ）。 */
  aacExport?: boolean;
  /** 録音のミニウィンドウを開く（開いていれば前へ出す）。無ければボタンを出さない。 */
  openRecorderWindow?(): Promise<void>;
  /** 主のウィンドウを前へ出す（ミニウィンドウから）。 */
  showMainWindow?(): Promise<void>;
  /** ミニウィンドウを閉じる（ミニウィンドウから）。 */
  closeRecorderWindow?(): Promise<void>;
  /** 録音中はミニウィンドウを必ず出す。終わったら（`false`）、自動で出した窓だけを閉じる。 */
  keepRecorderWindow?(recording: boolean): Promise<void>;
  /** ミニウィンドウを動かし始める（ミニウィンドウから、押している間）。 */
  dragRecorderWindow?(): Promise<void>;
  /** 主のウィンドウのタイトルバーを画面が描くときの操作。OS の枠があるなら無い。 */
  windowFrame?: WindowFrame;
  /** 主のウィンドウの題とタスクバーの進み具合を変える。 */
  setTaskbarStatus?(status: TaskbarStatus): Promise<void>;
  /**
   * 主のウィンドウを閉じようとしたときに知らせる（登録しているあいだは閉じるのを止める）。
   * 確認したら `confirmClose` で閉じる。無い（Mock）ときは確認しない。
   */
  onCloseRequested?(handler: () => void): Unsubscribe;
  /** 確認のうえで主のウィンドウを閉じる（アプリが終わる）。 */
  confirmClose?(): Promise<void>;
  /**
   * 録音の予約の時計（1 つだけ。前の時刻とは置き換わる）。`null` でやめる。待つ間は PC を自動で眠らせない。
   * 時刻になったら `onAlarm` で知らせる。無ければ予約を出さない。
   */
  setAlarm?(at: number | null): Promise<void>;
  onAlarm?(handler: () => void): Unsubscribe;
  /** 書類のフォルダー。 */
  documentsDir?(): Promise<string>;
  /** OS の通知（トースト）を出す。 */
  notify?(title: string, body: string): Promise<void>;
  /**
   * エクスプローラーで開いた .vdoc のうち、まだ開いていないもの（受け取ると空になる）。
   * 起動時の引数と、起動中にもう一度開いたもの。無い（Mock）ときは扱わない。
   */
  takeLaunchFiles?(): Promise<string[]>;
  /**
   * 起動中に .vdoc が開かれたことを知らせる（中身は `takeLaunchFiles` で受け取る）。
   * 受け取れるようになったら、まず 1 回呼ぶ（登録までに届いた分・起動時の分を取りこぼさない）。
   */
  onOpenFiles?(handler: () => void): Unsubscribe;
}
