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
      title="録音を終了しますか？"
      body={
        "終了すると、この文書に続きを録音できません（次の録音は新しい文書になります）。\n" +
        (paused
          ? "録音は今、休止しています。続きを録るなら「休止のまま戻る」を選んでください。"
          : "あとで続きを録るなら「休止する」を選んでください。確認している間も録音は続いています。")
      }
      confirmLabel="終了する"
      secondaryLabel={paused ? undefined : "休止する"}
      cancelLabel={paused ? "休止のまま戻る" : "録音を続ける"}
      onConfirm={onStop}
      onSecondary={onPause}
      onCancel={onCancel}
    />
  );
}
