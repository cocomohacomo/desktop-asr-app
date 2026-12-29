import type { MenuCommandId, QuickLayout } from "./editorCommands.ts";

/** 最後まで残すもの（名前は縮め、保存の状態は印だけにしてある）。 */
const KEPT: readonly MenuCommandId[] = ["saveState", "documentName"];

/** 窓が狭いときに「…」へ移す順（右の終わりの 1 つ・左の先頭の 2 つは最後まで残す）。 */
export function dropOrder({ left, center, right }: QuickLayout): MenuCommandId[] {
  const order = [
    ...center.toReversed(),
    ...right.slice(0, -1).toReversed(),
    ...left.slice(2).toReversed(),
    ...right.slice(-1),
    ...left.slice(0, 2).toReversed(),
  ];
  return [
    ...order.filter((id) => !KEPT.includes(id)),
    ...KEPT.filter((id) => order.includes(id)),
  ];
}

/** ボタンの名前: すべて出す、見慣れた形の「元に戻す・やり直し」だけ省く、すべて省く。 */
export type QuickText = "all" | "most" | "none";

export interface FitTarget {
  /** 今の見た目が窓に収まっているか。 */
  fits: () => boolean;
  setText: (shown: QuickText) => void;
  setHidden: (hidden: readonly MenuCommandId[]) => void;
}

/** 収まるまで、名前を消し、それでも足りなければ順に「…」へ移す。移したものを返す。 */
export function fitQuickMenu(order: readonly MenuCommandId[], target: FitTarget): MenuCommandId[] {
  target.setHidden([]);
  for (const text of ["all", "most"] as const) {
    target.setText(text);
    if (target.fits()) return [];
  }
  target.setText("none");
  for (let n = 0; n < order.length; n += 1) {
    if (target.fits()) return order.slice(0, n);
    target.setHidden(order.slice(0, n + 1));
  }
  return [...order];
}
