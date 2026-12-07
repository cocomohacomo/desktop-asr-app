// 保存・プロジェクト・復旧の Mock 操作（APP-06/08/17）。
import type {
  AppDbBackupsView,
  BackupsView,
  Command,
  CommandResult,
  CoreEvent,
  DocumentView,
  LeftoverView,
  ProjectView,
  StatusView,
} from "@desktop-asr/contract";
import {
  defaultAppDbBackups,
  defaultBackups,
  defaultProject,
  emptyDocument,
  revision,
  sampleLeftovers,
} from "./projectState.ts";
import { type ScenarioName, id, idleStatus, loadScenario } from "./scenarios.ts";

export interface ProjectBundle {
  open: boolean;
  project: ProjectView;
  backups: BackupsView;
  leftovers: LeftoverView[];
  appDbBackups: AppDbBackupsView;
  forceSaveFail: boolean;
  nextRevisionSerial: number;
}

export function initialProjectBundle(name: ScenarioName): ProjectBundle {
  const path =
    name === "home"
      ? null
      : "C:/Users/mock/Documents/サンプル会議.vdoc";
  const dirty =
    name === "editing" ||
    name === "suggestions" ||
    name === "recording" ||
    name === "saveFailed" ||
    name === "leftovers";
  const readOnly =
    name === "readOnly"
      ? "ほかの PC がこの .vdoc を編集中です。"
      : undefined;
  const projectPath =
    name === "home"
      ? null
      : name === "readOnly"
        ? "C:/Users/mock/Documents/共有会議.vdoc"
        : path;
  const revisions =
    projectPath == null
      ? []
      : [
          revision(1, null, 1, "2026-12-06T10:00:00.000Z"),
          revision(
            2,
            id("r", 1),
            2,
            "2026-12-07T09:00:00.000Z",
            "復旧した編集を保存",
          ),
        ];
  return {
    open: name !== "home",
    project: defaultProject(projectPath, dirty, revisions, readOnly),
    backups: defaultBackups(projectPath),
    leftovers: name === "leftovers" || name === "home" ? sampleLeftovers() : [],
    appDbBackups: defaultAppDbBackups(),
    forceSaveFail: name === "saveFailed",
    nextRevisionSerial: revisions.length + 1,
  };
}

export function projectSnapshotEvents(bundle: ProjectBundle): CoreEvent[] {
  return [
    { type: "ProjectChanged", project: structuredClone(bundle.project) },
    { type: "BackupsChanged", backups: structuredClone(bundle.backups) },
    {
      type: "LeftoversChanged",
      leftovers: structuredClone(bundle.leftovers),
    },
    {
      type: "AppDbBackupsChanged",
      backups: structuredClone(bundle.appDbBackups),
    },
  ];
}

function fileName(path: string): string {
  return path.split(/[/\\]/).at(-1) ?? path;
}

function rejectUnsaved(): CommandResult {
  return {
    status: "rejected",
    code: "UnsavedChanges",
    message: "保存していない変更があります。破棄して続行するか、先に保存してください。",
  };
}

export interface ProjectMutators {
  getDocument: () => DocumentView;
  setDocument: (document: DocumentView) => void;
  getStatus: () => StatusView;
  setStatus: (status: StatusView) => void;
  clearHistory: () => void;
  emitAll: (events: CoreEvent[]) => void;
  fullSnapshot: () => CoreEvent[];
}

export function handleProjectCommand(
  command: Command,
  bundle: ProjectBundle,
  mutators: ProjectMutators,
): CommandResult | null {
  const syncProjectDirty = (dirty: boolean) => {
    bundle.project = { ...bundle.project, dirty };
  };

  const requireDiscard = (discardUnsaved?: boolean): CommandResult | null => {
    if (bundle.project.dirty && !discardUnsaved) return rejectUnsaved();
    return null;
  };

  const loadNamed = (scenario: ScenarioName, path: string | null) => {
    const loaded = loadScenario(scenario);
    mutators.setDocument(structuredClone(loaded.document));
    mutators.setStatus(structuredClone(loaded.status));
    mutators.clearHistory();
    bundle.open = true;
    bundle.forceSaveFail = scenario === "saveFailed";
    const revisions =
      path == null
        ? []
        : [
            revision(
              bundle.nextRevisionSerial,
              null,
              1,
              new Date().toISOString(),
            ),
          ];
    if (path) bundle.nextRevisionSerial += 1;
    bundle.project = defaultProject(
      path,
      loaded.status.save.state === "dirty",
      revisions,
    );
    bundle.backups = defaultBackups(path);
  };

  if (command.type === "Save") {
    if (bundle.project.readOnly) {
      return {
        status: "rejected",
        code: "Locked",
        message:
          bundle.project.readOnly +
          " 別名で保存すると編集できます。",
      };
    }
    if (!bundle.project.path) {
      return {
        status: "rejected",
        code: "SaveLocationRequired",
        message: "保存先が未設定です。名前を付けて保存してください。",
      };
    }
    mutators.setStatus({
      ...mutators.getStatus(),
      save: { state: "saving", lastSavedAt: mutators.getStatus().save.lastSavedAt },
    });
    mutators.emitAll([
      {
        type: "StatusChanged",
        status: structuredClone(mutators.getStatus()),
      },
    ]);
    if (bundle.forceSaveFail) {
      mutators.setStatus({
        ...mutators.getStatus(),
        save: {
          state: "failed",
          lastSavedAt: mutators.getStatus().save.lastSavedAt,
        },
      });
      mutators.emitAll([
        {
          type: "StatusChanged",
          status: structuredClone(mutators.getStatus()),
        },
        {
          type: "Notice",
          level: "error",
          code: "saveFailed",
          message: "ディスクへの書き込みに失敗しました。",
        },
      ]);
      return { status: "accepted" };
    }
    const createdAt = new Date().toISOString();
    const parent = bundle.project.baseRevision;
    const next = revision(
      bundle.nextRevisionSerial,
      parent,
      (bundle.project.revisions.at(-1)?.generation ?? 0) + 1,
      createdAt,
    );
    bundle.nextRevisionSerial += 1;
    const revisions = [...bundle.project.revisions, next].slice(-10);
    bundle.project = {
      ...bundle.project,
      dirty: false,
      revisions,
      baseRevision: next.id,
    };
    mutators.setStatus({
      ...mutators.getStatus(),
      save: { state: "saved", lastSavedAt: createdAt },
      issues: mutators
        .getStatus()
        .issues.filter((issue) => issue.code !== "saveFailed"),
    });
    mutators.emitAll([
      {
        type: "StatusChanged",
        status: structuredClone(mutators.getStatus()),
      },
      { type: "ProjectChanged", project: structuredClone(bundle.project) },
      {
        type: "Notice",
        level: "info",
        code: "saved",
        message: "保存しました。",
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "SaveAs") {
    const createdAt = new Date().toISOString();
    const next = revision(
      bundle.nextRevisionSerial,
      null,
      1,
      createdAt,
    );
    bundle.nextRevisionSerial += 1;
    bundle.forceSaveFail = false;
    bundle.project = {
      path: command.path,
      name: fileName(command.path),
      dirty: false,
      revisions: [next],
      baseRevision: next.id,
      // 別名保存でロック解除
    };
    bundle.backups = defaultBackups(command.path);
    mutators.setStatus({
      ...mutators.getStatus(),
      save: { state: "saved", lastSavedAt: createdAt },
    });
    mutators.emitAll([
      {
        type: "StatusChanged",
        status: structuredClone(mutators.getStatus()),
      },
      { type: "ProjectChanged", project: structuredClone(bundle.project) },
      { type: "BackupsChanged", backups: structuredClone(bundle.backups) },
      {
        type: "Notice",
        level: "info",
        code: "saved",
        message: "名前を付けて保存しました。",
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "NewProject") {
    const blocked = requireDiscard(command.discardUnsaved);
    if (blocked) return blocked;
    mutators.setDocument(emptyDocument());
    mutators.setStatus(idleStatus());
    mutators.clearHistory();
    bundle.open = true;
    bundle.forceSaveFail = false;
    bundle.project = defaultProject(null, false, []);
    bundle.backups = defaultBackups(null);
    mutators.emitAll(mutators.fullSnapshot());
    return { status: "accepted" };
  }

  if (command.type === "OpenProject") {
    const blocked = requireDiscard(command.discardUnsaved);
    if (blocked) return blocked;
    if (command.path.includes("missing")) {
      return {
        status: "rejected",
        code: "ProjectUnreadable",
        message: "プロジェクトを開けませんでした。",
      };
    }
    loadNamed("editing", command.path);
    mutators.emitAll(mutators.fullSnapshot());
    return { status: "accepted" };
  }

  if (command.type === "CloseProject") {
    const blocked = requireDiscard(command.discardUnsaved);
    if (blocked) return blocked;
    mutators.setDocument(emptyDocument());
    mutators.setStatus(idleStatus());
    mutators.clearHistory();
    bundle.open = false;
    bundle.forceSaveFail = false;
    bundle.project = defaultProject(null, false, []);
    bundle.backups = defaultBackups(null);
    mutators.emitAll(mutators.fullSnapshot());
    return { status: "accepted" };
  }

  if (command.type === "ImportAudio") {
    const blocked = requireDiscard(false);
    if (blocked && bundle.project.dirty) return blocked;
    loadNamed("editing", null);
    bundle.project = {
      ...bundle.project,
      name: fileName(command.path) || "無題",
      dirty: true,
    };
    mutators.setStatus({
      ...mutators.getStatus(),
      save: { state: "dirty" },
    });
    mutators.emitAll(mutators.fullSnapshot());
    mutators.emitAll([
      {
        type: "Notice",
        level: "info",
        code: "imported",
        message: "音声を取り込みました。保存先はまだありません。",
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "RestoreRevision") {
    const blocked = requireDiscard(command.discardUnsaved);
    if (blocked) return blocked;
    const target = bundle.project.revisions.find(
      (item) => item.id === command.revisionId,
    );
    if (!target) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "指定の Revision が見つかりません。",
      };
    }
    bundle.project = {
      ...bundle.project,
      dirty: false,
      baseRevision: target.id,
    };
    syncProjectDirty(false);
    mutators.setStatus({
      ...mutators.getStatus(),
      save: {
        state: "saved",
        lastSavedAt: target.createdAt,
      },
    });
    mutators.emitAll([
      { type: "DocumentSnapshot", document: mutators.getDocument() },
      {
        type: "StatusChanged",
        status: structuredClone(mutators.getStatus()),
      },
      { type: "ProjectChanged", project: structuredClone(bundle.project) },
      {
        type: "Notice",
        level: "info",
        code: "revisionRestored",
        message: "保存履歴を基点に戻しました。",
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "BackupProject") {
    if (!bundle.project.path) {
      return {
        status: "rejected",
        code: "SaveLocationRequired",
        message: "保存済みのプロジェクトだけバックアップできます。",
      };
    }
    bundle.backups = {
      ...bundle.backups,
      running: true,
    };
    mutators.emitAll([
      { type: "BackupsChanged", backups: structuredClone(bundle.backups) },
    ]);
    const item = {
      id: `bak-${Date.now()}`,
      createdAt: new Date().toISOString(),
      generation: bundle.project.revisions.at(-1)?.generation ?? 0,
      size: 2_097_152,
      source: bundle.project.path,
    };
    bundle.backups = {
      ...bundle.backups,
      running: false,
      items: [...bundle.backups.items, item].slice(-10),
    };
    mutators.emitAll([
      { type: "BackupsChanged", backups: structuredClone(bundle.backups) },
      {
        type: "Notice",
        level: "info",
        code: "backupCreated",
        message: "バックアップを作成しました。",
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "RestoreBackup") {
    const blocked = requireDiscard(command.discardUnsaved);
    if (blocked) return blocked;
    const item = bundle.backups.items.find((b) => b.id === command.backupId);
    if (!item) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "バックアップが見つかりません。",
      };
    }
    loadNamed("editing", command.path ?? item.source);
    mutators.emitAll(mutators.fullSnapshot());
    mutators.emitAll([
      {
        type: "Notice",
        level: "info",
        code: "backupRestored",
        message: "バックアップから復元しました。",
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "SetBackupInterval") {
    if (command.minutes < 10) {
      return {
        status: "rejected",
        code: "InvalidSetting",
        message: "バックアップ間隔は 10 分以上です。",
      };
    }
    bundle.backups = {
      ...bundle.backups,
      intervalMinutes: command.minutes,
    };
    mutators.emitAll([
      { type: "BackupsChanged", backups: structuredClone(bundle.backups) },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "SetAutosaveInterval") {
    if (command.minutes != null) {
      if (command.minutes < 10 || command.minutes > 120 || command.minutes % 10 !== 0) {
        return {
          status: "rejected",
          code: "InvalidSetting",
          message: "自動保存は無効、または 10〜120 分（10 分刻み）です。",
        };
      }
    }
    bundle.backups = {
      ...bundle.backups,
      autosaveMinutes: command.minutes ?? undefined,
    };
    mutators.emitAll([
      { type: "BackupsChanged", backups: structuredClone(bundle.backups) },
      {
        type: "Notice",
        level: "info",
        code: "autosaveUpdated",
        message:
          command.minutes == null
            ? "自動保存を無効にしました。"
            : bundle.project.path
              ? `自動保存を ${command.minutes} 分に設定しました。`
              : `自動保存を ${command.minutes} 分に設定しました（保存先のあるプロジェクトだけが対象です）。`,
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "RecoverLeftover") {
    const blocked = requireDiscard(command.discardUnsaved);
    if (blocked) return blocked;
    const leftover = bundle.leftovers.find((l) => l.id === command.leftoverId);
    if (!leftover) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "復旧データが見つかりません。",
      };
    }
    if (!leftover.verified) {
      return {
        status: "rejected",
        code: "FileAccess",
        message: leftover.problem ?? "復旧データを検証できません。",
      };
    }
    loadNamed("editing", leftover.target);
    bundle.leftovers = bundle.leftovers.filter((l) => l.id !== leftover.id);
    mutators.emitAll(mutators.fullSnapshot());
    mutators.emitAll([
      {
        type: "Notice",
        level: "info",
        code: "leftoverRecovered",
        message: "残存データから復旧しました。",
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "DiscardLeftover") {
    const leftover = bundle.leftovers.find((l) => l.id === command.leftoverId);
    if (!leftover) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "復旧データが見つかりません。",
      };
    }
    bundle.leftovers = bundle.leftovers.filter((l) => l.id !== leftover.id);
    mutators.emitAll([
      {
        type: "LeftoversChanged",
        leftovers: structuredClone(bundle.leftovers),
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "BackupAppDb") {
    if (bundle.appDbBackups.unavailable) {
      return {
        status: "rejected",
        code: "FeatureUnavailable",
        message: bundle.appDbBackups.unavailable,
      };
    }
    bundle.appDbBackups = { ...bundle.appDbBackups, working: true };
    mutators.emitAll([
      {
        type: "AppDbBackupsChanged",
        backups: structuredClone(bundle.appDbBackups),
      },
    ]);
    const item = {
      id: `appdb-${Date.now()}`,
      createdAt: new Date().toISOString(),
      dictionaries: 2,
      terms: 40,
    };
    bundle.appDbBackups = {
      unavailable: null,
      working: false,
      items: [item, ...bundle.appDbBackups.items].slice(0, 7),
    };
    mutators.emitAll([
      {
        type: "AppDbBackupsChanged",
        backups: structuredClone(bundle.appDbBackups),
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "RestoreAppDb") {
    const item = bundle.appDbBackups.items.find(
      (b) => b.id === command.backupId,
    );
    if (!item) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "アプリ DB バックアップが見つかりません。",
      };
    }
    mutators.emitAll([
      {
        type: "Notice",
        level: "info",
        code: "appDbRestored",
        message: "アプリ管理 DB を復元しました。",
      },
    ]);
    return { status: "accepted" };
  }

  return null;
}

export function markProjectDirty(bundle: ProjectBundle): void {
  bundle.project = { ...bundle.project, dirty: true };
}
