// 取り込み前の音声検査の Mock（APP-09, UX-08）。拡張子と名前で結果を決める。
import type { AudioInspectionView } from "@desktop-asr/contract";

const SUPPORTED = new Set(["wav", "flac", "mp3", "ogg"]);
const ENVIRONMENT = new Set(["m4a", "aac", "mp4", "wma"]);

export function mockInspectAudio(path: string): AudioInspectionView {
  const fileName = path.split(/[\\/]/).pop() || path;
  const extension = fileName.includes(".")
    ? fileName.split(".").pop()!.toLowerCase()
    : "";
  const base: AudioInspectionView = {
    path,
    fileName,
    verdict: "unsupported",
    format: extension ? extension.toUpperCase() : null,
    sampleRate: null,
    channels: null,
    frames: null,
    sizeBytes: null,
    message: null,
  };
  if (fileName.includes("missing")) {
    return {
      ...base,
      verdict: "unreadable",
      message: "音声ファイルを開けません: ファイルが見つかりません。",
    };
  }
  if (fileName.includes("broken")) {
    return {
      ...base,
      verdict: "broken",
      sizeBytes: 1_048_576,
      message:
        "音声の途中から先を読めません（ファイルが途中で切れている可能性があります）。",
    };
  }
  const decoded = {
    ...base,
    sampleRate: 48_000,
    channels: 2,
    frames: 48_000 * 132,
    sizeBytes: 25_344_000,
  };
  if (SUPPORTED.has(extension)) return { ...decoded, verdict: "supported" };
  if (ENVIRONMENT.has(extension)) {
    return {
      ...decoded,
      verdict: "environmentDependent",
      message:
        "この PC ではデコードできました。形式は OS・環境のデコーダーに依ります。",
    };
  }
  return {
    ...base,
    message: "音声の形式を判別できません。",
  };
}
