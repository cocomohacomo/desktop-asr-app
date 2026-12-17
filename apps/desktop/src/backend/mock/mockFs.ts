import { downloadBytes } from "../../app/download.ts";
// Mock のファイルシステム（アプリのファイル選択ウィンドウを試すため）。書き出したファイルも足す。
import type { DirEntry } from "../Backend.ts";

const HOME = "C:/Users/mock";

const tree = new Map<string, DirEntry[]>([
  [
    HOME,
    [
      { name: "Desktop", kind: "dir" },
      { name: "Documents", kind: "dir" },
      { name: "Music", kind: "dir" },
      { name: "Videos", kind: "dir" },
    ],
  ],
  [`${HOME}/Desktop`, [{ name: "メモ.txt", kind: "file", size: 1_204, modified: "2026-12-10T09:12:00Z" }]],
  [
    `${HOME}/Documents`,
    [
      { name: "batch-out", kind: "dir" },
      { name: "議事録", kind: "dir" },
      { name: "サンプル会議.vdoc", kind: "file", size: 2_481_664, modified: "2026-12-06T03:00:00Z" },
      { name: "週次定例.vdoc", kind: "file", size: 1_822_720, modified: "2026-12-13T01:30:00Z" },
      { name: "asr-settings.json", kind: "file", size: 3_412, modified: "2026-12-01T08:00:00Z" },
    ],
  ],
  [`${HOME}/Documents/batch-out`, []],
  [`${HOME}/Documents/議事録`, [{ name: "11月定例.docx", kind: "file", size: 24_310, modified: "2026-11-28T06:00:00Z" }]],
  [
    `${HOME}/Music`,
    [
      { name: "meeting.wav", kind: "file", size: 57_600_044, modified: "2026-12-06T02:50:00Z" },
      { name: "a.wav", kind: "file", size: 9_600_044, modified: "2026-12-11T04:00:00Z" },
      { name: "b.wav", kind: "file", size: 12_800_044, modified: "2026-12-11T04:10:00Z" },
      { name: "interview.mp3", kind: "file", size: 8_421_120, modified: "2026-12-09T07:20:00Z" },
    ],
  ],
  [
    `${HOME}/Videos`,
    [
      { name: "a.mp4", kind: "file", size: 120_400_000, modified: "2026-12-12T05:00:00Z" },
      { name: "b.mp4", kind: "file", size: 88_100_000, modified: "2026-12-12T05:30:00Z" },
    ],
  ],
]);

export const MOCK_FILE_ROOTS = [
  { label: "デスクトップ", path: `${HOME}/Desktop` },
  { label: "ドキュメント", path: `${HOME}/Documents` },
  { label: "ミュージック", path: `${HOME}/Music` },
  { label: "ビデオ", path: `${HOME}/Videos` },
  { label: "ホーム", path: HOME },
];

export function mockListDirectory(path: string): DirEntry[] | null {
  const entries = tree.get(path.replace(/\/+$/, ""));
  return entries ? entries.map((e) => ({ ...e })) : null;
}

/** 書き出したファイルを一覧に足し、ブラウザの保存（ダウンロード）にも渡す。 */
export function mockWriteFile(path: string, data: Uint8Array) {
  const at = path.lastIndexOf("/");
  const dir = path.slice(0, at);
  const name = path.slice(at + 1);
  const list = tree.get(dir);
  if (list) {
    const entry: DirEntry = { name, kind: "file", size: data.length, modified: new Date().toISOString() };
    const i = list.findIndex((e) => e.name === name);
    if (i >= 0) list[i] = entry;
    else list.push(entry);
  }
  downloadBytes(name, data);
}
