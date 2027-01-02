/** Tab で止まる部品。 */
export const FOCUSABLE =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/**
 * Tab をパネルの中で回すときの次の位置。端で外へ出るときだけ位置を返す（それ以外は
 * ブラウザの既定の移動に任せて `null`）。今の位置が中に無ければ先頭（Shift なら末尾）。
 */
export function nextTrapIndex(
  current: number,
  count: number,
  backward: boolean,
): number | null {
  if (count === 0) return null;
  if (current < 0) return backward ? count - 1 : 0;
  if (backward && current === 0) return count - 1;
  if (!backward && current === count - 1) return 0;
  return null;
}
