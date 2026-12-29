import type { FilePickerMode } from "../components/FilePickerDialog.tsx";

/** アプリのファイル選択ウィンドウで聞くパスの種類。 */
export type PickerKind =
  | "open"
  | "import"
  | "importVideo"
  | "importMedia"
  | "saveAs"
  | "exportSettings"
  | "importSettings"
  | "exportKeyBindings"
  | "importKeyBindings"
  | "batchPaths"
  | "batchOutput"
  | "relocate"
  | "exportFile";

/** 設定の画面から選ぶファイル。 */
export type SettingsPathKind = Extract<
  PickerKind,
  "exportSettings" | "importSettings" | "exportKeyBindings" | "importKeyBindings"
>;

export interface PickerMeta {
  title: string;
  confirmLabel: string;
  mode: FilePickerMode;
  filter: { label: string; extensions: readonly string[] } | null;
  /** Mock・試験の設定で最初に入れておくパス。 */
  initialPath: string;
}

export const AUDIO_EXTENSIONS = ["wav", "mp3", "m4a", "flac", "ogg", "aac", "wma", "opus"] as const;
export const VIDEO_EXTENSIONS = ["mp4", "mov", "mkv", "webm", "avi"] as const;

const AUDIO = { label: "音声", extensions: AUDIO_EXTENSIONS };
const VIDEO = { label: "動画", extensions: VIDEO_EXTENSIONS };
const MEDIA = { label: "音声・動画", extensions: [...AUDIO_EXTENSIONS, ...VIDEO_EXTENSIONS] };
const VDOC = { label: "プロジェクト", extensions: ["vdoc"] };
const JSON_FILE = { label: "設定ファイル", extensions: ["json"] };

const HOME = "C:/Users/mock";

export const PICKER_META: Record<PickerKind, PickerMeta> = {
  open: { title: "プロジェクトを開く", confirmLabel: "開く", mode: "open", filter: VDOC, initialPath: `${HOME}/Documents/サンプル会議.vdoc` },
  import: { title: "音声ファイルを取り込む", confirmLabel: "取り込む", mode: "openMany", filter: AUDIO, initialPath: `${HOME}/Music/meeting.wav` },
  importVideo: { title: "動画ファイルを取り込む", confirmLabel: "取り込む", mode: "openMany", filter: VIDEO, initialPath: `${HOME}/Videos/a.mp4, ${HOME}/Videos/b.mp4` },
  importMedia: { title: "動画・音声ファイルを読み込む", confirmLabel: "読み込む", mode: "openMany", filter: MEDIA, initialPath: `${HOME}/Music/meeting.wav` },
  saveAs: { title: "名前を付けて保存", confirmLabel: "保存", mode: "save", filter: VDOC, initialPath: `${HOME}/Documents/無題.vdoc` },
  exportSettings: { title: "設定の書き出し先", confirmLabel: "書き出す", mode: "save", filter: JSON_FILE, initialPath: `${HOME}/Documents/asr-settings.json` },
  importSettings: { title: "設定ファイルを選ぶ", confirmLabel: "取り込む", mode: "open", filter: JSON_FILE, initialPath: `${HOME}/Documents/asr-settings.json` },
  exportKeyBindings: { title: "キーの割り当ての書き出し先", confirmLabel: "書き出す", mode: "save", filter: JSON_FILE, initialPath: `${HOME}/Documents/vdoc-keys.json` },
  importKeyBindings: { title: "キーの割り当てのファイルを選ぶ", confirmLabel: "取り込む", mode: "open", filter: JSON_FILE, initialPath: `${HOME}/Documents/vdoc-keys.json` },
  batchPaths: { title: "まとめて文字起こしする音声・動画", confirmLabel: "追加", mode: "openMany", filter: MEDIA, initialPath: `${HOME}/Music/a.wav, ${HOME}/Music/b.wav` },
  batchOutput: { title: "結果を保存するフォルダ", confirmLabel: "このフォルダにする", mode: "folder", filter: null, initialPath: `${HOME}/Documents/batch-out` },
  relocate: { title: "音声ファイルの場所", confirmLabel: "このファイルにする", mode: "open", filter: AUDIO, initialPath: `${HOME}/Music/meeting.wav` },
  exportFile: { title: "書き出し先", confirmLabel: "書き出す", mode: "save", filter: null, initialPath: `${HOME}/Documents/無題.txt` },
};

/** 保存のとき、提案された名前（ファイル名だけならフォルダを補う）から最初のパスを作る。 */
export function pickerInitialPath(kind: PickerKind, suggested?: string): string {
  const base = PICKER_META[kind].initialPath;
  if (!suggested) return base;
  if (/[\\/]/.test(suggested)) return suggested.replace(/\\/g, "/");
  const folder = base.slice(0, base.lastIndexOf("/"));
  return `${folder}/${suggested}`;
}
