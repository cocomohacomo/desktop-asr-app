import type { FilePickerMode } from "../components/FilePickerDialog.tsx";
import { tr } from "../i18n.ts";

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

const AUDIO = { label: tr("common.audio"), extensions: AUDIO_EXTENSIONS };
const VIDEO = { label: tr("pathKinds.videoLabel"), extensions: VIDEO_EXTENSIONS };
const MEDIA = { label: tr("pathKinds.mediaLabel"), extensions: [...AUDIO_EXTENSIONS, ...VIDEO_EXTENSIONS] };
const VDOC = { label: tr("pathKinds.vdocLabel"), extensions: ["vdoc"] };
const JSON_FILE = { label: tr("pathKinds.jsonFileLabel"), extensions: ["json"] };

const HOME = "C:/Users/mock";

export const PICKER_META: Record<PickerKind, PickerMeta> = {
  open: { title: tr("common.openProject"), confirmLabel: tr("common.open"), mode: "open", filter: VDOC, initialPath: tr("pathKinds.openInitialPath", { home: HOME }) },
  import: { title: tr("pathKinds.importTitle"), confirmLabel: tr("pathKinds.importConfirmLabel"), mode: "openMany", filter: AUDIO, initialPath: `${HOME}/Music/meeting.wav` },
  importVideo: { title: tr("pathKinds.importVideoTitle"), confirmLabel: tr("pathKinds.importConfirmLabel"), mode: "openMany", filter: VIDEO, initialPath: `${HOME}/Videos/a.mp4, ${HOME}/Videos/b.mp4` },
  importMedia: { title: tr("pathKinds.importMediaTitle"), confirmLabel: tr("pathKinds.importMediaConfirmLabel"), mode: "openMany", filter: MEDIA, initialPath: `${HOME}/Music/meeting.wav` },
  saveAs: { title: tr("common.saveAs"), confirmLabel: tr("common.save"), mode: "save", filter: VDOC, initialPath: tr("pathKinds.saveAsInitialPath", { home: HOME }) },
  exportSettings: { title: tr("pathKinds.exportSettingsTitle"), confirmLabel: tr("pathKinds.exportSettingsConfirmLabel"), mode: "save", filter: JSON_FILE, initialPath: `${HOME}/Documents/asr-settings.json` },
  importSettings: { title: tr("pathKinds.importSettingsTitle"), confirmLabel: tr("pathKinds.importConfirmLabel"), mode: "open", filter: JSON_FILE, initialPath: `${HOME}/Documents/asr-settings.json` },
  exportKeyBindings: { title: tr("pathKinds.exportKeyBindingsTitle"), confirmLabel: tr("pathKinds.exportSettingsConfirmLabel"), mode: "save", filter: JSON_FILE, initialPath: `${HOME}/Documents/vdoc-keys.json` },
  importKeyBindings: { title: tr("pathKinds.importKeyBindingsTitle"), confirmLabel: tr("pathKinds.importConfirmLabel"), mode: "open", filter: JSON_FILE, initialPath: `${HOME}/Documents/vdoc-keys.json` },
  batchPaths: { title: tr("pathKinds.batchPathsTitle"), confirmLabel: tr("common.add"), mode: "openMany", filter: MEDIA, initialPath: `${HOME}/Music/a.wav, ${HOME}/Music/b.wav` },
  batchOutput: { title: tr("pathKinds.batchOutputTitle"), confirmLabel: tr("pathKinds.batchOutputConfirmLabel"), mode: "folder", filter: null, initialPath: `${HOME}/Documents/batch-out` },
  relocate: { title: tr("pathKinds.relocateTitle"), confirmLabel: tr("pathKinds.relocateConfirmLabel"), mode: "open", filter: AUDIO, initialPath: `${HOME}/Music/meeting.wav` },
  exportFile: { title: tr("pathKinds.exportFileTitle"), confirmLabel: tr("pathKinds.exportSettingsConfirmLabel"), mode: "save", filter: null, initialPath: tr("pathKinds.exportFileInitialPath", { home: HOME }) },
};

/** 保存のとき、提案された名前（ファイル名だけならフォルダを補う）から最初のパスを作る。 */
export function pickerInitialPath(kind: PickerKind, suggested?: string): string {
  const base = PICKER_META[kind].initialPath;
  if (!suggested) return base;
  if (/[\\/]/.test(suggested)) return suggested.replace(/\\/g, "/");
  const folder = base.slice(0, base.lastIndexOf("/"));
  return `${folder}/${suggested}`;
}
