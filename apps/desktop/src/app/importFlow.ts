import type { AudioInspectionView } from "@desktop-asr/contract";

/** 取り込みに進める判定か（APP-09）。環境依存はこの PC でデコードできたので進める。 */
export function canImport(inspection: AudioInspectionView | null): boolean {
  return (
    inspection?.verdict === "supported" ||
    inspection?.verdict === "environmentDependent"
  );
}

export const VERDICT_LABEL: Record<AudioInspectionView["verdict"], string> = {
  supported: "デコード確認済み",
  environmentDependent: "環境依存（この PC でデコード確認済み）",
  unsupported: "非対応の形式",
  broken: "デコードできない（破損の可能性）",
  unreadable: "ファイルを開けない",
};

/** 取り込んだ音声から作る .vdoc の名前（拡張子を差し替える）。 */
export function suggestedProjectName(fileName: string): string {
  const dot = fileName.lastIndexOf(".");
  const stem = dot > 0 ? fileName.slice(0, dot) : fileName;
  return `${stem || "無題"}.vdoc`;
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
