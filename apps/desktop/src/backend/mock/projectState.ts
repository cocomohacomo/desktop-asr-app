// プロジェクト・バックアップ・残存一時ファイルの Mock 初期値。
import type {
  AppDbBackupsView,
  BackupsView,
  DocumentView,
  LeftoverView,
  ProjectView,
  RevisionView,
} from "@desktop-asr/contract";
import { id } from "./scenarios.ts";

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
