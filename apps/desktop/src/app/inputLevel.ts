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
