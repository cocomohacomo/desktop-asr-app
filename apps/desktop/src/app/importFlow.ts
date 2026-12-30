import { t } from "../locales/index.ts";
import type { AudioInspectionView } from "@desktop-asr/contract";

/** 取り込みに進める判定か（APP-09）。環境依存はこの PC でデコードできたので進める。 */
export function canImport(inspection: AudioInspectionView | null): boolean {
  return (
    inspection?.verdict === "supported" ||
    inspection?.verdict === "environmentDependent"
  );
}

export const VERDICT_LABEL: Record<AudioInspectionView["verdict"], string> = {
  supported: t("importFlow.verdictLabelSupported"),
  environmentDependent: t("importFlow.verdictLabelEnvironmentDependent"),
  unsupported: t("importFlow.verdictLabelUnsupported"),
  broken: t("importFlow.verdictLabelBroken"),
  unreadable: t("importFlow.verdictLabelUnreadable"),
};

/** 取り込んだ音声から作る .vdoc の名前（拡張子を差し替える）。 */
export function suggestedProjectName(fileName: string): string {
  const dot = fileName.lastIndexOf(".");
  const stem = dot > 0 ? fileName.slice(0, dot) : fileName;
  return `${stem || t("common.untitled")}.vdoc`;
}

/** ファイルの親フォルダ。区切りが無いときはパスそのもの。 */
export function sourceFolder(filePath: string): string {
  const slash = Math.max(filePath.lastIndexOf("/"), filePath.lastIndexOf("\\"));
  if (slash <= 0) return filePath;
  return filePath.slice(0, slash);
}

/** フォルダとファイル名を、元のパスの区切りでつなぐ。 */
export function joinPath(folder: string, name: string): string {
  const sep = folder.includes("\\") && !folder.includes("/") ? "\\" : "/";
  if (folder.endsWith("/") || folder.endsWith("\\")) return `${folder}${name}`;
  return `${folder}${sep}${name}`;
}

/**
 * 取り込みの保存先。既定は音声・動画ファイルのフォルダ。
 * そこに書けないときは一時フォルダ。
 */
export function resolveImportFolder(
  sourcePath: string,
  canWrite: boolean,
  tempDir: string,
): { folder: string; fallback: boolean } {
  const folder = sourceFolder(sourcePath);
  if (canWrite) return { folder, fallback: false };
  return { folder: tempDir, fallback: true };
}

/** バイト数を `25.3 MB` のように出す。 */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(1)} ${units[unit]}`;
}
