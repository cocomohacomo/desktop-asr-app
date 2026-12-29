import { QUICK_PLACES, type MenuCommandId, type QuickLayout, type QuickPlace } from "./editorCommands.ts";

/** 並びの中で 1 つ動かす。端なら同じ並び。 */
export function moveItem<T>(items: readonly T[], id: T, by: -1 | 1): readonly T[] {
  const at = items.indexOf(id);
  const to = at + by;
  if (at < 0 || to < 0 || to >= items.length) return items;
  const next = [...items];
  next.splice(at, 1);
  next.splice(to, 0, id);
  return next;
}

/** コマンドを置き場所の終わりへ置く（ほかの場所にあれば移す）。`null` なら外す。 */
export function placeCommand(layout: QuickLayout, id: MenuCommandId, place: QuickPlace | null): QuickLayout {
  const next = Object.fromEntries(
    QUICK_PLACES.map((p) => [p.id, layout[p.id].filter((x) => x !== id)]),
  ) as Record<QuickPlace, MenuCommandId[]>;
  if (place) next[place].push(id);
  return next;
}
