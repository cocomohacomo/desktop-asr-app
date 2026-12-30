import { t } from "../locales/index.ts";
import type { NoticeLevel, RejectCode } from "@desktop-asr/contract";

/**
 * エラー・警告の共通説明（UX-13）。何が起きたか（見出し・本文）に加えて、
 * 影響（何ができない・何が起きた）、データの状態（何が守られているか）、次の操作を示す。
 * データの状態は確かに言えるものだけを書く（言えないコードは `preserved` を持たない）。
 */
export interface NoticeGuide {
  impact: string;
  preserved?: string;
  next: string;
  /** 次の操作へ 1 クリックで進むボタン（C1）。無ければ説明だけ。 */
  action?: NoticeAction;
}

/** 知らせから進める次の操作。画面側（AppShell）が実行する。 */
export type NoticeAction = "saveAs" | "openAsrSettings" | "openSettings";

export const NOTICE_ACTION_LABELS: Record<NoticeAction, string> = {
  saveAs: t("noticeGuide.noticeActionLabelsSaveAs"),
  openAsrSettings: t("noticeGuide.noticeActionLabelsOpenAsrSettings"),
  openSettings: t("noticeGuide.noticeActionLabelsOpenSettings"),
};

const SAVED_FILE = t("noticeGuide.savedFile");
const EDITS_KEPT =
  t("noticeGuide.editsKept");
const SETTINGS_KEPT = t("noticeGuide.settingsKept");
const NOTHING_CHANGED = t("noticeGuide.nothingChanged");

const GUIDES: Record<string, NoticeGuide> = {
  saveFailed: {
    impact: t("noticeGuide.saveFailedImpact"),
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: t("noticeGuide.saveFailedNext"),
    action: "saveAs",
  },
  saveFailedFull: {
    impact: t("noticeGuide.diskFullImpact"),
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: t("noticeGuide.diskFullNext"),
    action: "saveAs",
  },
  saveFailedDenied: {
    impact: t("noticeGuide.noPermissionImpact"),
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: t("noticeGuide.noPermissionNext"),
    action: "saveAs",
  },
  saveFailedBusy: {
    impact:
      t("noticeGuide.fileInUseImpact"),
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: t("noticeGuide.fileInUseNext"),
    action: "saveAs",
  },
  saveFailedMissing: {
    impact:
      t("noticeGuide.destinationMissingImpact"),
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: t("noticeGuide.destinationMissingNext"),
    action: "saveAs",
  },
  editJournalFailed: {
    impact:
      t("noticeGuide.editJournalFailedImpact"),
    preserved: EDITS_KEPT,
    next: t("noticeGuide.editJournalFailedNext"),
  },
  saveConflict: {
    impact: t("noticeGuide.changedOutsideImpact"),
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: t("noticeGuide.changedOutsideNext"),
    action: "saveAs",
  },
  readOnly: {
    impact: t("noticeGuide.readOnlyImpact"),
    preserved: SAVED_FILE,
    next: t("noticeGuide.readOnlyNext"),
    action: "saveAs",
  },
  recordingDeviceLost: {
    impact: t("noticeGuide.micLostImpact"),
    preserved: t("noticeGuide.micLostPreserved"),
    next: t("noticeGuide.micLostNext"),
    action: "openSettings",
  },
  recordingInputPartial: {
    impact: t("noticeGuide.recordingInputPartialImpact"),
    preserved: t("noticeGuide.recordingInputPartialPreserved"),
    next: t("noticeGuide.recordingInputPartialNext"),
  },
  recordingDeviceChanged: {
    impact: t("noticeGuide.recordingDeviceChangedImpact"),
    preserved: t("noticeGuide.micLostPreserved"),
    next: t("noticeGuide.recordingDeviceChangedNext"),
  },
  recordingPersistFailed: {
    impact: t("noticeGuide.recordingPersistFailedImpact"),
    preserved: t("noticeGuide.recordingPersistFailedPreserved"),
    next: t("noticeGuide.recordingPersistFailedNext"),
  },
  recordingUnsaved: {
    impact: t("noticeGuide.recordingUnsavedImpact"),
    preserved:
      t("noticeGuide.recordingUnsavedPreserved"),
    next: t("noticeGuide.recordingUnsavedNext"),
  },
  recordingUnsavedLimit: {
    impact: t("noticeGuide.recordingUnsavedLimitImpact"),
    preserved: t("noticeGuide.recordingUnsavedLimitPreserved"),
    next: t("noticeGuide.recordingUnsavedLimitNext"),
  },
  recordingOverrun: {
    impact: t("noticeGuide.recordingOverrunImpact"),
    preserved: t("noticeGuide.recordingOverrunPreserved"),
    next: t("noticeGuide.recordingOverrunNext"),
  },
  recordingGaps: {
    impact: t("noticeGuide.recordingGapsImpact"),
    preserved: t("noticeGuide.recordingGapsPreserved"),
    next: t("noticeGuide.recordingGapsNext"),
  },
  asrFailed: {
    impact: t("noticeGuide.asrStoppedImpact"),
    preserved: t("noticeGuide.asrStoppedPreserved"),
    next: t("noticeGuide.asrStoppedNext"),
    action: "openAsrSettings",
  },
  asrStartNotSaved: {
    impact: t("noticeGuide.asrNotStartedImpact"),
    preserved: t("noticeGuide.saveAsPreserved"),
    next: t("noticeGuide.asrNotStartedNext"),
    action: "saveAs",
  },
  asrUnavailable: {
    impact: t("noticeGuide.asrUnavailableImpact"),
    preserved: t("noticeGuide.asrUnavailablePreserved"),
    next: t("noticeGuide.asrUnavailableNext"),
    action: "openAsrSettings",
  },
  asrInputLost: {
    impact: t("noticeGuide.asrInputLostImpact"),
    preserved: t("noticeGuide.asrInputLostPreserved"),
    next: t("noticeGuide.asrInputLostNext"),
  },
  audioDamaged: {
    impact: t("noticeGuide.audioDamagedImpact"),
    preserved: t("noticeGuide.audioDamagedPreserved"),
    next: t("noticeGuide.audioDamagedNext"),
  },
  engineConfigFailed: {
    impact: t("noticeGuide.asrApplyImpact"),
    preserved: t("noticeGuide.asrApplyPreserved"),
    next: t("noticeGuide.asrApplyNext"),
    action: "openAsrSettings",
  },
  reRecognitionFailed: {
    impact: t("noticeGuide.reRecognitionFailedImpact"),
    preserved: t("noticeGuide.reRecognitionFailedPreserved"),
    next: t("noticeGuide.reRecognitionFailedNext"),
  },
  playbackFailed: {
    impact: t("noticeGuide.playbackFailedImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.playbackFailedNext"),
  },
  settingsNotSaved: {
    impact: t("noticeGuide.settingsSaveImpact"),
    preserved: t("noticeGuide.settingsSavePreserved"),
    next: t("noticeGuide.settingsSaveNext"),
    action: "openSettings",
  },
  dictionaryNotWritten: {
    impact: t("noticeGuide.dictionaryNotWrittenImpact"),
    preserved: t("noticeGuide.dictionaryNotWrittenPreserved"),
    next: t("noticeGuide.dictionaryNotWrittenNext"),
  },
  appDbBackupFailed: {
    impact: t("noticeGuide.appDbBackupFailedImpact"),
    preserved: t("noticeGuide.appDbBackupFailedPreserved", { settingsKept: SETTINGS_KEPT }),
    next: t("noticeGuide.dictionaryNotWrittenNext"),
  },
  appDbRestoreFailed: {
    impact: t("noticeGuide.settingsRestoreImpact"),
    preserved: SETTINGS_KEPT,
    next: t("noticeGuide.settingsRestoreNext"),
    action: "openSettings",
  },
  backupFailed: {
    impact: t("noticeGuide.backupFailedImpact"),
    preserved: t("noticeGuide.backupFailedPreserved", { savedFile: SAVED_FILE }),
    next: t("noticeGuide.dictionaryNotWrittenNext"),
  },
  batchJobFailed: {
    impact: t("noticeGuide.batchJobFailedImpact"),
    preserved: t("noticeGuide.batchJobFailedPreserved"),
    next: t("noticeGuide.batchJobFailedNext"),
  },
  voiceprintAccessDenied: {
    impact: t("noticeGuide.voiceprintAccessDeniedImpact"),
    preserved: t("noticeGuide.voiceprintAccessDeniedPreserved"),
    next: t("noticeGuide.voiceprintAccessDeniedNext"),
  },
  voiceprintFailed: {
    impact: t("noticeGuide.voiceprintFailedImpact"),
    preserved: t("noticeGuide.voiceprintAccessDeniedPreserved"),
    next: t("noticeGuide.voiceprintFailedNext"),
  },
};

const REJECT_GUIDES: Record<RejectCode, NoticeGuide> = {
  Locked: {
    impact: t("noticeGuide.lockedImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.lockedNext"),
  },
  Saving: {
    impact: t("noticeGuide.savingImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.savingNext"),
  },
  StaleRevision: {
    impact: t("noticeGuide.staleRevisionImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.staleRevisionNext"),
  },
  NoValidTime: {
    impact: t("noticeGuide.noValidTimeImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.noValidTimeNext"),
  },
  NoTargetSegment: {
    impact: t("noticeGuide.noTargetSegmentImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.noTargetSegmentNext"),
  },
  SplitAtEdge: {
    impact: t("noticeGuide.splitAtEdgeImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.splitAtEdgeNext"),
  },
  SplitTimeUndetermined: {
    impact: t("noticeGuide.splitTimeUndeterminedImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.splitTimeUndeterminedNext"),
  },
  MergeNotAdjacent: {
    impact: t("noticeGuide.mergeNotAdjacentImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.mergeNotAdjacentNext"),
  },
  ChunksNotAdjacent: {
    impact: t("noticeGuide.mergeNotAdjacentImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.chunksNotAdjacentNext"),
  },
  SegmentsNotAdjacent: {
    impact: t("noticeGuide.segmentsNotAdjacentImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.segmentsNotAdjacentNext"),
  },
  GraphemeBoundary: {
    impact: t("noticeGuide.graphemeBoundaryImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.graphemeBoundaryNext"),
  },
  PendingEdit: {
    impact: t("noticeGuide.pendingEditImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.pendingEditNext"),
  },
  InvariantViolation: {
    impact: t("noticeGuide.invariantViolationImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.invariantViolationNext"),
  },
  MemoryLimited: {
    impact: t("noticeGuide.memoryImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.memoryNext"),
    action: "openAsrSettings",
  },
  FeatureUnavailable: {
    impact: t("noticeGuide.unsupportedImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.unsupportedNext"),
    action: "openAsrSettings",
  },
  UnknownVoiceprint: {
    impact: t("noticeGuide.unknownVoiceprintImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.unknownVoiceprintNext"),
  },
  VoiceprintBusy: {
    impact: t("noticeGuide.voiceprintBusyImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.voiceprintBusyNext"),
  },
  UnsavedChanges: {
    impact: t("noticeGuide.unsavedChangesImpact"),
    preserved: EDITS_KEPT,
    next: t("noticeGuide.unsavedChangesNext"),
  },
  SaveLocationRequired: {
    impact: t("noticeGuide.noDestinationImpact"),
    preserved: EDITS_KEPT,
    next: t("noticeGuide.noDestinationNext"),
    action: "saveAs",
  },
  ProjectUnreadable: {
    impact: t("noticeGuide.projectUnreadableImpact"),
    preserved: t("noticeGuide.projectUnreadablePreserved"),
    next: t("noticeGuide.projectUnreadableNext"),
  },
  UnknownItem: {
    impact: t("noticeGuide.unknownItemImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.unknownItemNext"),
  },
  InvalidSetting: {
    impact: t("noticeGuide.invalidSettingImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.invalidSettingNext"),
  },
  FileAccess: {
    impact: t("noticeGuide.fileAccessImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.fileAccessNext"),
  },
  NotImplemented: {
    impact: t("noticeGuide.notImplementedImpact"),
    preserved: NOTHING_CHANGED,
    next: t("noticeGuide.notImplementedNext"),
  },
};

/** 影響と次の操作を持つ知らせか。 */
export function hasNoticeGuide(code: string): boolean {
  return Object.hasOwn(GUIDES, code);
}

/** 知らせの説明。情報（info）や対応表に無い警告は `null`、無いエラーは汎用の説明。 */
export function noticeGuide(
  code: string,
  level: NoticeLevel,
): NoticeGuide | null {
  if (Object.hasOwn(GUIDES, code)) return GUIDES[code] ?? null;
  if (level === "error") {
    return {
      impact: t("noticeGuide.impact"),
      next: t("noticeGuide.next"),
    };
  }
  return null;
}

/** コマンドの拒否の説明。 */
export function rejectGuide(code: RejectCode): NoticeGuide {
  return REJECT_GUIDES[code];
}
