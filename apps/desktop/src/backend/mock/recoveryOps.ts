// 残った録音・未保存編集の復旧 Mock（APP-17 / v0.18–v0.20）。
import type {
  Command,
  CommandResult,
  CoreEvent,
  RecoveryView,
} from "@desktop-asr/contract";

export interface RecoveryBundle {
  recoveries: RecoveryView[];
}

export function initialRecoveryBundle(
  enabled: boolean,
): RecoveryBundle {
  if (!enabled) return { recoveries: [] };
  return {
    recoveries: [
      {
        id: "rec-ok-1",
        kind: "recording",
        path: "C:/Users/mock/AppData/Local/desktop-asr/recovery/ok.wav",
        createdAt: "2026-12-07T07:00:00.000Z",
        sampleRate: 16_000,
        channels: 1,
        frames: 16_000 * 45,
        discardedBytes: 4096,
        problem: null,
      },
      {
        id: "rec-bad-1",
        kind: "recording",
        path: "C:/Users/mock/AppData/Local/desktop-asr/recovery/bad.wav",
        createdAt: "2026-12-07T06:00:00.000Z",
        sampleRate: 16_000,
        channels: 1,
        frames: 0,
        discardedBytes: 0,
        problem: "ヘッダを読めません。",
      },
      {
        id: "rec-edits-1",
        kind: "edits",
        path: "C:/Users/mock/AppData/Local/desktop-asr/recovery/edits.json",
        projectPath: "C:/Users/mock/Documents/サンプル会議.vdoc",
        title: "サンプル会議",
        createdAt: "2026-12-07T08:30:00.000Z",
        sampleRate: 16_000,
        channels: 1,
        frames: 16_000 * 60,
        discardedBytes: 0,
        problem: null,
      },
    ],
  };
}

export function recoverySnapshotEvents(
  bundle: RecoveryBundle,
): CoreEvent[] {
  return [
    {
      type: "RecoveriesChanged",
      recoveries: structuredClone(bundle.recoveries),
    },
  ];
}

export interface RecoveryMutators {
  emitAll: (events: CoreEvent[]) => void;
  openFromRecovery: (recovery: RecoveryView) => void;
}

export function handleRecoveryCommand(
  command: Command,
  bundle: RecoveryBundle,
  mutators: RecoveryMutators,
  projectDirty: boolean,
): CommandResult | null {
  if (command.type === "ApplyRecovery") {
    if (projectDirty && !command.discardUnsaved) {
      return {
        status: "rejected",
        code: "UnsavedChanges",
        message:
          "保存していない変更があります。破棄して続行するか、先に保存してください。",
      };
    }
    const recovery = bundle.recoveries.find((r) => r.id === command.recoveryId);
    if (!recovery) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "復旧データが見つかりません。",
      };
    }
    if (recovery.problem) {
      return {
        status: "rejected",
        code: "FileAccess",
        message: recovery.problem,
      };
    }
    mutators.openFromRecovery(recovery);
    bundle.recoveries = bundle.recoveries.filter(
      (r) => r.id !== command.recoveryId,
    );
    const isEdits = recovery.kind === "edits";
    mutators.emitAll([
      ...recoverySnapshotEvents(bundle),
      {
        type: "Notice",
        level: "info",
        code: isEdits ? "editsRecovered" : "recoveryApplied",
        message: isEdits
          ? recovery.projectPath
            ? "未保存の編集を元の .vdoc に重ねて開きました。"
            : "未保存の編集を新しいプロジェクトとして開きました。"
          : "残った録音を開きました。",
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "DiscardRecoveryLater") {
    const recovery = bundle.recoveries.find((r) => r.id === command.recoveryId);
    if (!recovery) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "復旧データが見つかりません。",
      };
    }
    mutators.emitAll([
      {
        type: "Notice",
        level: "info",
        code: "recoveryDeferred",
        message: "この復旧は後で確認します。",
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "DeleteRecovery") {
    const recovery = bundle.recoveries.find((r) => r.id === command.recoveryId);
    if (!recovery) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "復旧データが見つかりません。",
      };
    }
    bundle.recoveries = bundle.recoveries.filter(
      (r) => r.id !== command.recoveryId,
    );
    mutators.emitAll(recoverySnapshotEvents(bundle));
    return { status: "accepted" };
  }

  return null;
}
