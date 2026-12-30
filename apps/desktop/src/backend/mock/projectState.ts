// プロジェクト・バックアップ・残存一時ファイルの Mock 初期値。
import type {
  AppDbBackupsView,
  BackupsView,
  DocumentView,
  LeftoverView,
  ProjectMetadataView,
  ProjectView,
  RevisionView,
} from "@desktop-asr/contract";
import { id } from "./scenarios.ts";
import { emptyMetadata } from "../../app/projectMetadata.ts";

export function emptyDocument(): DocumentView {
  return {
    docRevision: 1,
    audio: null,
    chunks: [],
    segments: [],
    speakers: [],
    locks: [],
  };
}

export function revision(
  serial: number,
  parent: string | null,
  generation: number,
  createdAt: string,
  note?: string,
): RevisionView {
  return {
    id: id("r", serial),
    parent,
    createdAt,
    generation,
    changed: ["transcript"],
    ...(note ? { note } : {}),
  };
}

/** 開いたサンプルのメタ情報（ホームと編集画面の表示を確かめる）。 */
export function sampleMetadata(): ProjectMetadataView {
  return {
    title: "定例会議（12 月）",
    description: "予算と来期の体制について。",
    author: "山田 太郎",
    recordedAt: "2026-12-01T10:00",
    recordedEndAt: "2026-12-01T10:42",
    location: "本社 3F 会議室",
    participants: ["山田", "佐藤", "鈴木"],
    tags: ["会議", "予算"],
    custom: [{ key: "案件番号", value: "PJ-2026-014" }],
  };
}

export function defaultProject(
  path: string | null,
  dirty: boolean,
  revisions: RevisionView[] = [],
  readOnly?: string,
): ProjectView {
  const name = path
    ? path.split(/[/\\]/).at(-1) ?? "無題"
    : "無題";
  return {
    path,
    name,
    dirty,
    revisions,
    baseRevision: revisions.at(-1)?.id ?? null,
    ...(readOnly ? { readOnly } : {}),
    metadata: path ? sampleMetadata() : emptyMetadata(),
    info: {
      projectId: "p-mock-0001",
      createdAt: revisions[0]?.createdAt ?? new Date().toISOString(),
      createdBy: "desktop-asr (mock)",
      updatedAt: revisions.at(-1)?.createdAt ?? null,
    },
  };
}

export function defaultBackups(
  source: string | null,
): BackupsView {
  if (!source) {
    return {
      available: true,
      reason: null,
      intervalMinutes: 30,
      autosaveMinutes: undefined,
      running: false,
      items: [],
    };
  }
  return {
    available: true,
    reason: null,
    intervalMinutes: 30,
    autosaveMinutes: undefined,
    running: false,
    items: [
      {
        id: "bak-001",
        createdAt: "2026-12-07T01:00:00.000Z",
        generation: 1,
        size: 1_048_576,
        source,
      },
    ],
  };
}

export function defaultAppDbBackups(): AppDbBackupsView {
  return {
    unavailable: null,
    working: false,
    items: [
      {
        id: "appdb-001",
        createdAt: "2026-12-06T12:00:00.000Z",
        dictionaries: 2,
        terms: 40,
      },
    ],
  };
}

export function sampleLeftovers(): LeftoverView[] {
  return [
    {
      id: "left-ok-1",
      path: "C:/Users/mock/AppData/Local/desktop-asr/tmp/save-ok.vdoc.tmp",
      target: "C:/Users/mock/Documents/会議メモ.vdoc",
      verified: true,
      problem: null,
      updatedAt: "2026-12-07T08:30:00.000Z",
    },
    {
      id: "left-bad-1",
      path: "C:/Users/mock/AppData/Local/desktop-asr/tmp/save-bad.vdoc.tmp",
      target: "C:/Users/mock/Documents/破損候補.vdoc",
      verified: false,
      problem: "ZIP 構造の検査に失敗しました。",
      updatedAt: null,
    },
  ];
}
