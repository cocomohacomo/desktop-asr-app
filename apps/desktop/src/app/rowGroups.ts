/**
 * 見えていない間は配置を省くまとまり（段落のまとまり。長い段落では、その中の行のまとまりも）の印。
 *
 * 省かれているまとまりの中の発話の位置を読むと、その場で配置を計算させてしまう。まとまりそのものの
 * 位置は計算なしで読めるので、画面の高さから発話を探すときは、先にまとまりを探してから中を見る。
 */
export const ROW_GROUP_ATTR = "data-row-group";

/** `lo` 以上 `hi` 未満で、`before` が成り立たなくなる最初の番号。 */
export function firstNot(lo: number, hi: number, before: (index: number) => boolean): number {
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (before(mid)) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/**
 * 画面上の高さ `y` を含む（無ければ、すぐ下の）まとまりの、発話の番号の範囲 [start, end)。
 * まとまりがどれも `y` より上なら、最後の発話の次を返す。
 */
export function rowGroupAt(
  body: ParentNode,
  indexOf: ReadonlyMap<string, number>,
  y: number,
): { start: number; end: number } {
  const all = [...body.querySelectorAll<HTMLElement>(`[${ROW_GROUP_ATTR}]`)];
  const outer = all.filter((group) => !group.parentElement?.closest(`[${ROW_GROUP_ATTR}]`));
  const find = (groups: readonly HTMLElement[]) =>
    firstNot(0, groups.length, (i) => groups[i]!.getBoundingClientRect().bottom <= y);
  const startOf = (group: HTMLElement | undefined) => {
    const id = group?.querySelector<HTMLElement>("[data-segment]")?.dataset.segment;
    return id === undefined ? undefined : indexOf.get(id);
  };
  const at = find(outer);
  const start = startOf(outer[at]) ?? indexOf.size;
  const end = startOf(outer[at + 1]) ?? indexOf.size;
  const inner = [...(outer[at]?.querySelectorAll<HTMLElement>(`[${ROW_GROUP_ATTR}]`) ?? [])];
  if (inner.length === 0) return { start, end };
  // 長い段落の行のまとまり。あいだに短い段落が挟まることもあるので、1 つ前の始まりから見る。
  const near = find(inner);
  return { start: startOf(inner[near - 1]) ?? start, end: startOf(inner[near + 1]) ?? end };
}

/** まとまりの中の配置が、いま省かれているか。中の要素で確かめる（まとまり自身は省かれない）。 */
export function isSkipped(group: HTMLElement): boolean {
  const inside = group.querySelector<HTMLElement>("[data-segment]");
  return inside?.checkVisibility?.({ contentVisibilityAuto: true }) === false;
}
