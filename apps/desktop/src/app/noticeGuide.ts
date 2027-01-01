import type { NoticeLevel, RejectCode } from "@desktop-asr/contract";
import { tr } from "../i18n.ts";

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
  saveAs: tr("noticeGuide.noticeActionLabelsSaveAs"),
  openAsrSettings: tr("noticeGuide.noticeActionLabelsOpenAsrSettings"),
  openSettings: tr("noticeGuide.noticeActionLabelsOpenSettings"),
};

const SAVED_FILE = tr("noticeGuide.savedFile");
const EDITS_KEPT =
  tr("noticeGuide.editsKept");
const SETTINGS_KEPT = tr("noticeGuide.settingsKept");
const NOTHING_CHANGED = tr("noticeGuide.nothingChanged");

const GUIDES: Record<string, NoticeGuide> = {
  saveFailed: {
    impact: tr("noticeGuide.saveFailedSaveAsImpact"),
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: tr("noticeGuide.saveFailedSaveAsNext"),
    action: "saveAs",
  },
  saveFailedFull: {
    impact: tr("noticeGuide.saveFailedFullSaveAsImpact"),
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: tr("noticeGuide.saveFailedFullSaveAsNext"),
    action: "saveAs",
  },
  saveFailedDenied: {
    impact: tr("noticeGuide.saveFailedDeniedSaveAsImpact"),
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: tr("noticeGuide.saveFailedDeniedSaveAsNext"),
    action: "saveAs",
  },
  saveFailedBusy: {
    impact:
      tr("noticeGuide.saveFailedBusySaveAsImpact"),
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: tr("noticeGuide.saveFailedBusySaveAsNext"),
    action: "saveAs",
  },
  saveFailedMissing: {
    impact:
      tr("noticeGuide.saveFailedMissingSaveAsImpact"),
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: tr("noticeGuide.saveFailedMissingSaveAsNext"),
    action: "saveAs",
  },
  editJournalFailed: {
    impact:
      tr("noticeGuide.editJournalFailedImpact"),
    preserved: EDITS_KEPT,
    next: tr("noticeGuide.editJournalFailedNext"),
  },
  saveConflict: {
    impact: tr("noticeGuide.saveConflictSaveAsImpact"),
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: tr("noticeGuide.saveConflictSaveAsNext"),
    action: "saveAs",
  },
  readOnly: {
    impact: tr("noticeGuide.readOnlySaveAsImpact"),
    preserved: SAVED_FILE,
    next: tr("noticeGuide.readOnlySaveAsNext"),
    action: "saveAs",
  },
  recordingDeviceLost: {
    impact: tr("noticeGuide.recordingDeviceLostOpenSettingsImpact"),
    preserved: tr("noticeGuide.recordingDeviceLostOpenSettingsPreserved"),
    next: tr("noticeGuide.recordingDeviceLostOpenSettingsNext"),
    action: "openSettings",
  },
  recordingInputPartial: {
    impact: tr("noticeGuide.recordingInputPartialImpact"),
    preserved: tr("noticeGuide.recordingInputPartialPreserved"),
    next: tr("noticeGuide.recordingInputPartialNext"),
  },
  recordingDeviceChanged: {
    impact: tr("noticeGuide.recordingDeviceChangedImpact"),
    preserved: tr("noticeGuide.recordingDeviceLostOpenSettingsPreserved"),
    next: tr("noticeGuide.recordingDeviceChangedNext"),
  },
  recordingPersistFailed: {
    impact: tr("noticeGuide.recordingPersistFailedImpact"),
    preserved: tr("noticeGuide.recordingPersistFailedPreserved"),
    next: tr("noticeGuide.recordingPersistFailedNext"),
  },
  recordingUnsaved: {
    impact: tr("noticeGuide.recordingUnsavedImpact"),
    preserved:
      tr("noticeGuide.recordingUnsavedPreserved"),
    next: tr("noticeGuide.recordingUnsavedNext"),
  },
  recordingUnsavedLimit: {
    impact: tr("noticeGuide.recordingUnsavedLimitImpact"),
    preserved: tr("noticeGuide.recordingUnsavedLimitPreserved"),
    next: tr("noticeGuide.recordingUnsavedLimitNext"),
  },
  recordingOverrun: {
    impact: tr("noticeGuide.recordingOverrunImpact"),
    preserved: tr("noticeGuide.recordingOverrunPreserved"),
    next: tr("noticeGuide.recordingOverrunNext"),
  },
  recordingGaps: {
    impact: tr("noticeGuide.recordingGapsImpact"),
    preserved: tr("noticeGuide.recordingGapsPreserved"),
    next: tr("noticeGuide.recordingGapsNext"),
  },
  asrFailed: {
    impact: tr("noticeGuide.asrFailedOpenAsrSettingsImpact"),
    preserved: tr("noticeGuide.asrFailedOpenAsrSettingsPreserved"),
    next: tr("noticeGuide.asrFailedOpenAsrSettingsNext"),
    action: "openAsrSettings",
  },
  asrStartNotSaved: {
    impact: tr("noticeGuide.asrStartNotSavedSaveAsImpact"),
    preserved: tr("noticeGuide.asrStartNotSavedSaveAsPreserved"),
    next: tr("noticeGuide.asrStartNotSavedSaveAsNext"),
    action: "saveAs",
  },
  asrUnavailable: {
    impact: tr("noticeGuide.asrUnavailableOpenAsrSettingsImpact"),
    preserved: tr("noticeGuide.asrUnavailableOpenAsrSettingsPreserved"),
    next: tr("noticeGuide.asrUnavailableOpenAsrSettingsNext"),
    action: "openAsrSettings",
  },
  asrInputLost: {
    impact: tr("noticeGuide.asrInputLostImpact"),
    preserved: tr("noticeGuide.asrInputLostPreserved"),
    next: tr("noticeGuide.asrInputLostNext"),
  },
  audioDamaged: {
    impact: tr("noticeGuide.audioDamagedImpact"),
    preserved: tr("noticeGuide.audioDamagedPreserved"),
    next: tr("noticeGuide.audioDamagedNext"),
  },
  engineConfigFailed: {
    impact: tr("noticeGuide.engineConfigFailedOpenAsrSettingsImpact"),
    preserved: tr("noticeGuide.engineConfigFailedOpenAsrSettingsPreserved"),
    next: tr("noticeGuide.engineConfigFailedOpenAsrSettingsNext"),
    action: "openAsrSettings",
  },
  reRecognitionFailed: {
    impact: tr("noticeGuide.reRecognitionFailedImpact"),
    preserved: tr("noticeGuide.reRecognitionFailedPreserved"),
    next: tr("noticeGuide.reRecognitionFailedNext"),
  },
  playbackFailed: {
    impact: tr("noticeGuide.playbackFailedImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.playbackFailedNext"),
  },
  settingsNotSaved: {
    impact: tr("noticeGuide.settingsNotSavedOpenSettingsImpact"),
    preserved: tr("noticeGuide.settingsNotSavedOpenSettingsPreserved"),
    next: tr("noticeGuide.settingsNotSavedOpenSettingsNext"),
    action: "openSettings",
  },
  dictionaryNotWritten: {
    impact: tr("noticeGuide.dictionaryNotWrittenImpact"),
    preserved: tr("noticeGuide.dictionaryNotWrittenPreserved"),
    next: tr("noticeGuide.dictionaryNotWrittenNext"),
  },
  appDbBackupFailed: {
    impact: tr("noticeGuide.appDbBackupFailedImpact"),
    preserved: tr("noticeGuide.appDbBackupFailedPreserved", { settingsKept: SETTINGS_KEPT }),
    next: tr("noticeGuide.dictionaryNotWrittenNext"),
  },
  appDbRestoreFailed: {
    impact: tr("noticeGuide.appDbRestoreFailedOpenSettingsImpact"),
    preserved: SETTINGS_KEPT,
    next: tr("noticeGuide.appDbRestoreFailedOpenSettingsNext"),
    action: "openSettings",
  },
  backupFailed: {
    impact: tr("noticeGuide.backupFailedImpact"),
    preserved: tr("noticeGuide.backupFailedPreserved", { savedFile: SAVED_FILE }),
    next: tr("noticeGuide.dictionaryNotWrittenNext"),
  },
  batchJobFailed: {
    impact: tr("noticeGuide.batchJobFailedImpact"),
    preserved: tr("noticeGuide.batchJobFailedPreserved"),
    next: tr("noticeGuide.batchJobFailedNext"),
  },
  voiceprintAccessDenied: {
    impact: tr("noticeGuide.voiceprintAccessDeniedImpact"),
    preserved: tr("noticeGuide.voiceprintAccessDeniedPreserved"),
    next: tr("noticeGuide.voiceprintAccessDeniedNext"),
  },
  voiceprintOtherModel: {
    impact: tr("noticeGuide.voiceprintOtherModelImpact"),
    preserved: tr("noticeGuide.voiceprintAccessDeniedPreserved"),
    next: tr("noticeGuide.voiceprintOtherModelNext"),
  },
  voiceprintFailed: {
    impact: tr("noticeGuide.voiceprintFailedImpact"),
    preserved: tr("noticeGuide.voiceprintAccessDeniedPreserved"),
    next: tr("noticeGuide.voiceprintFailedNext"),
  },
};

const REJECT_GUIDES: Record<RejectCode, NoticeGuide> = {
  Locked: {
    impact: tr("noticeGuide.lockedImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.lockedNext"),
  },
  Saving: {
    impact: tr("noticeGuide.savingImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.savingNext"),
  },
  StaleRevision: {
    impact: tr("noticeGuide.staleRevisionImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.staleRevisionNext"),
  },
  NoValidTime: {
    impact: tr("noticeGuide.noValidTimeImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.noValidTimeNext"),
  },
  NoTargetSegment: {
    impact: tr("noticeGuide.noTargetSegmentImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.noTargetSegmentNext"),
  },
  SplitAtEdge: {
    impact: tr("noticeGuide.splitAtEdgeImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.splitAtEdgeNext"),
  },
  SplitTimeUndetermined: {
    impact: tr("noticeGuide.splitTimeUndeterminedImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.splitTimeUndeterminedNext"),
  },
  MergeNotAdjacent: {
    impact: tr("noticeGuide.mergeNotAdjacentImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.mergeNotAdjacentNext"),
  },
  ChunksNotAdjacent: {
    impact: tr("noticeGuide.mergeNotAdjacentImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.chunksNotAdjacentNext"),
  },
  SegmentsNotAdjacent: {
    impact: tr("noticeGuide.segmentsNotAdjacentImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.segmentsNotAdjacentNext"),
  },
  GraphemeBoundary: {
    impact: tr("noticeGuide.graphemeBoundaryImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.graphemeBoundaryNext"),
  },
  PendingEdit: {
    impact: tr("noticeGuide.pendingEditImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.pendingEditNext"),
  },
  InvariantViolation: {
    impact: tr("noticeGuide.invariantViolationImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.invariantViolationNext"),
  },
  MemoryLimited: {
    impact: tr("noticeGuide.memoryLimitedOpenAsrSettingsImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.memoryLimitedOpenAsrSettingsNext"),
    action: "openAsrSettings",
  },
  FeatureUnavailable: {
    impact: tr("noticeGuide.featureUnavailableOpenAsrSettingsImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.featureUnavailableOpenAsrSettingsNext"),
    action: "openAsrSettings",
  },
  UnknownVoiceprint: {
    impact: tr("noticeGuide.unknownVoiceprintImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.unknownVoiceprintNext"),
  },
  VoiceprintBusy: {
    impact: tr("noticeGuide.voiceprintBusyImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.voiceprintBusyNext"),
  },
  UnsavedChanges: {
    impact: tr("noticeGuide.unsavedChangesImpact"),
    preserved: EDITS_KEPT,
    next: tr("noticeGuide.unsavedChangesNext"),
  },
  SaveLocationRequired: {
    impact: tr("noticeGuide.saveLocationRequiredSaveAsImpact"),
    preserved: EDITS_KEPT,
    next: tr("noticeGuide.saveLocationRequiredSaveAsNext"),
    action: "saveAs",
  },
  ProjectUnreadable: {
    impact: tr("noticeGuide.projectUnreadableImpact"),
    preserved: tr("noticeGuide.projectUnreadablePreserved"),
    next: tr("noticeGuide.projectUnreadableNext"),
  },
  UnknownItem: {
    impact: tr("noticeGuide.unknownItemImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.unknownItemNext"),
  },
  InvalidSetting: {
    impact: tr("noticeGuide.invalidSettingImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.invalidSettingNext"),
  },
  FileAccess: {
    impact: tr("noticeGuide.fileAccessImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.fileAccessNext"),
  },
  NotImplemented: {
    impact: tr("noticeGuide.notImplementedImpact"),
    preserved: NOTHING_CHANGED,
    next: tr("noticeGuide.notImplementedNext"),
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
      impact: tr("noticeGuide.impact"),
      next: tr("noticeGuide.next"),
    };
  }
  return null;
}

/** コマンドの拒否の説明。 */
export function rejectGuide(code: RejectCode): NoticeGuide {
  return REJECT_GUIDES[code];
}
