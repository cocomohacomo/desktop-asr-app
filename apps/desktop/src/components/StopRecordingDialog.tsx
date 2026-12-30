import { t } from "../locales/index.ts";
import { ConfirmDialog } from "./ConfirmDialog.tsx";

/** 録音を終える前の確認。確認している間も録音は続く（音は欠けない）。 */
export function StopRecordingDialog({
  paused,
  onStop,
  onPause,
  onCancel,
}: {
  paused: boolean;
  onStop: () => void;
  onPause: () => void;
  onCancel: () => void;
}) {
  return (
    <ConfirmDialog
      title={t("stopRecordingDialog.title")}
      body={
        paused
          ? t("stopRecordingDialog.bodyPaused")
          : t("stopRecordingDialog.bodyRecording")
      }
      confirmLabel={t("stopRecordingDialog.confirmLabel")}
      secondaryLabel={paused ? undefined : t("stopRecordingDialog.secondaryLabel")}
      cancelLabel={paused ? t("stopRecordingDialog.backPaused") : t("stopRecordingDialog.continue")}
      onConfirm={onStop}
      onSecondary={onPause}
      onCancel={onCancel}
    />
  );
}
