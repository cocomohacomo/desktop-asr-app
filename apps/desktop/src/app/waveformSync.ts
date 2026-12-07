/** 波形と本文の同期状態（16.23.3 / AT-022）。 */
export type WaveformSyncMode = "synced" | "independent";

export type WaveformSyncEvent =
  | { type: "userScrolledWaveform" }
  | { type: "requestResync" }
  | { type: "seekFromTranscript" };

/**
 * 波形を直接操作したら independent になり、明示操作でのみ synced に戻る。
 * 再生位置の進行だけでは同期に戻さない（AT-022）。
 */
export function nextWaveformSync(
  current: WaveformSyncMode,
  event: WaveformSyncEvent,
): WaveformSyncMode {
  switch (event.type) {
    case "userScrolledWaveform":
      return "independent";
    case "requestResync":
    case "seekFromTranscript":
      return "synced";
    default:
      return current;
  }
}
