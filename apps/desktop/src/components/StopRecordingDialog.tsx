import { ConfirmDialog } from "./ConfirmDialog.tsx";
import { tr } from "../i18n.ts";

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
      title={tr("stopRecordingDialog.title")}
      body={
        tr("stopRecordingDialog.body") +
        (paused
          ? tr("stopRecordingDialog.body2")
          : tr("stopRecordingDialog.body3"))
      }
      confirmLabel={tr("common.finish")}
      secondaryLabel={paused ? undefined : tr("stopRecordingDialog.secondaryLabel")}
      cancelLabel={paused ? tr("stopRecordingDialog.cancelLabel") : tr("stopRecordingDialog.cancelLabel2")}
      onConfirm={onStop}
      onSecondary={onPause}
      onCancel={onCancel}
    />
  );
}
