import { t } from "../locales/index.ts";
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

const AUDIO = { label: t("pathKinds.audioLabel"), extensions: AUDIO_EXTENSIONS };
const VIDEO = { label: t("pathKinds.videoLabel"), extensions: VIDEO_EXTENSIONS };
const MEDIA = { label: t("pathKinds.mediaLabel"), extensions: [...AUDIO_EXTENSIONS, ...VIDEO_EXTENSIONS] };
const VDOC = { label: t("pathKinds.vdocLabel"), extensions: ["vdoc"] };
const JSON_FILE = { label: t("pathKinds.jsonFileLabel"), extensions: ["json"] };

const HOME = "C:/Users/mock";

export const PICKER_META: Record<PickerKind, PickerMeta> = {
  open: { title: t("pathKinds.openTitle"), confirmLabel: t("pathKinds.openConfirmLabel"), mode: "open", filter: VDOC, initialPath: t("pathKinds.openInitialPath", { home: HOME }) },
  import: { title: t("pathKinds.importTitle"), confirmLabel: t("pathKinds.importConfirmLabel"), mode: "openMany", filter: AUDIO, initialPath: `${HOME}/Music/meeting.wav` },
  importVideo: { title: t("pathKinds.importVideoTitle"), confirmLabel: t("pathKinds.importConfirmLabel"), mode: "openMany", filter: VIDEO, initialPath: `${HOME}/Videos/a.mp4, ${HOME}/Videos/b.mp4` },
  importMedia: { title: t("pathKinds.importMediaTitle"), confirmLabel: t("pathKinds.importMediaConfirmLabel"), mode: "openMany", filter: MEDIA, initialPath: `${HOME}/Music/meeting.wav` },
  saveAs: { title: t("common.saveAs"), confirmLabel: t("common.save"), mode: "save", filter: VDOC, initialPath: t("pathKinds.saveAsInitialPath", { home: HOME }) },
  exportSettings: { title: t("pathKinds.exportSettingsTitle"), confirmLabel: t("pathKinds.exportSettingsConfirmLabel"), mode: "save", filter: JSON_FILE, initialPath: `${HOME}/Documents/asr-settings.json` },
  importSettings: { title: t("pathKinds.importSettingsTitle"), confirmLabel: t("pathKinds.importConfirmLabel"), mode: "open", filter: JSON_FILE, initialPath: `${HOME}/Documents/asr-settings.json` },
  exportKeyBindings: { title: t("pathKinds.exportKeyBindingsTitle"), confirmLabel: t("pathKinds.exportSettingsConfirmLabel"), mode: "save", filter: JSON_FILE, initialPath: `${HOME}/Documents/vdoc-keys.json` },
  importKeyBindings: { title: t("pathKinds.importKeyBindingsTitle"), confirmLabel: t("pathKinds.importConfirmLabel"), mode: "open", filter: JSON_FILE, initialPath: `${HOME}/Documents/vdoc-keys.json` },
  batchPaths: { title: t("pathKinds.batchPathsTitle"), confirmLabel: t("pathKinds.batchPathsConfirmLabel"), mode: "openMany", filter: MEDIA, initialPath: `${HOME}/Music/a.wav, ${HOME}/Music/b.wav` },
  batchOutput: { title: t("pathKinds.batchOutputTitle"), confirmLabel: t("pathKinds.batchOutputConfirmLabel"), mode: "folder", filter: null, initialPath: `${HOME}/Documents/batch-out` },
  relocate: { title: t("pathKinds.relocateTitle"), confirmLabel: t("pathKinds.relocateConfirmLabel"), mode: "open", filter: AUDIO, initialPath: `${HOME}/Music/meeting.wav` },
  exportFile: { title: t("pathKinds.exportFileTitle"), confirmLabel: t("pathKinds.exportSettingsConfirmLabel"), mode: "save", filter: null, initialPath: t("pathKinds.exportFileInitialPath", { home: HOME }) },
};

/** 保存のとき、提案された名前（ファイル名だけならフォルダを補う）から最初のパスを作る。 */
export function pickerInitialPath(kind: PickerKind, suggested?: string): string {
  const base = PICKER_META[kind].initialPath;
  if (!suggested) return base;
  if (/[\\/]/.test(suggested)) return suggested.replace(/\\/g, "/");
  const folder = base.slice(0, base.lastIndexOf("/"));
  return `${folder}/${suggested}`;
}
