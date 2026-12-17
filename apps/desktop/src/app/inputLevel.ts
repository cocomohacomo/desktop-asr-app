/** 入力レベル（dBFS）をメーターの 0〜1 にする（-60 dBFS 以下は 0, UX-06）。 */
export const METER_FLOOR_DBFS = -60;

export function levelFraction(dbfs: number): number {
  if (!Number.isFinite(dbfs)) return 0;
  return Math.min(
    1,
    Math.max(0, (dbfs - METER_FLOOR_DBFS) / -METER_FLOOR_DBFS),
  );
}

/** 0〜1 の振幅を dBFS にする（Mock が使う）。 */
export function amplitudeDbfs(amplitude: number): number {
  return amplitude > 0 ? Math.max(-120, 20 * Math.log10(amplitude)) : -120;
}

/** 使うチャンネルの切り替え（全部選んだら「すべて」= null）。最後の 1 つは外せない。 */
export function toggleChannel(
  selected: readonly number[] | null,
  total: number,
  channel: number,
): number[] | null {
  const current = selected ?? Array.from({ length: total }, (_, i) => i);
  const next = current.includes(channel)
    ? current.filter((c) => c !== channel)
    : [...current, channel].sort((a, b) => a - b);
  if (next.length === 0) return [...current];
  return next.length === total ? null : next;
}

/** 「音が出ている」とみなすレベル（-50 dBFS。小さな BGM や声も拾い、無音のノイズは拾わない）。 */
export const SIGNAL_DBFS = -50;
/** 最後に音があってから、この時間は「音が出ている」と表示し続ける（話の切れ目で点滅させない）。 */
export const SIGNAL_HOLD_MS = 1200;

export type SignalState = "waiting" | "sound" | "silent";

/**
 * PC の音を取るときの表示（音が出ているか）。`lastSoundAt` は最後に {@link SIGNAL_DBFS} を超えた時刻、
 * `firstLevelAt` は最初にレベルが届いた時刻（どちらも ms、無ければ null）。
 */
export function signalState(
  lastSoundAt: number | null,
  firstLevelAt: number | null,
  now: number,
): SignalState {
  if (lastSoundAt !== null && now - lastSoundAt <= SIGNAL_HOLD_MS) return "sound";
  if (firstLevelAt === null) return "waiting";
  return "silent";
}

/** どれかのチャンネルが {@link SIGNAL_DBFS} を超えているか（`levels` は 0〜1）。 */
export function hasSignal(levels: readonly number[]): boolean {
  const threshold = levelFraction(SIGNAL_DBFS);
  return levels.some((level) => level > threshold);
}
