// 残った録音の復旧 Mock（APP-17 / v0.18）。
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
        path: "C:/Users/mock/AppData/Local/desktop-asr/recovery/bad.wav",
        createdAt: "2026-12-07T06:00:00.000Z",
        sampleRate: 16_000,
        channels: 1,
        frames: 0,
        discardedBytes: 0,
        problem: "ヘッダを読めません。",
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
    mutators.emitAll([
      ...recoverySnapshotEvents(bundle),
      {
        type: "Notice",
        level: "info",
        code: "recoveryApplied",
        message: "残った録音を開きました。",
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
    // 一覧から外さず、後でまた出す（Mock では Notice のみ）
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
