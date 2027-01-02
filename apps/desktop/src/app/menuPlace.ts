/** 窓の端から離す幅（px）。 */
const EDGE = 8;

interface Size {
  width: number;
  height: number;
}

/**
 * 押した所（キャレットなら文字の下端）に出すメニューの左上。下に入ればその下、入らなければ上、
 * どちらにも入らなければ、窓の中に全体が収まる所へ寄せる。
 */
export function menuPlace(at: { x: number; y: number }, menu: Size, view: Size): { left: number; top: number } {
  const left = Math.max(EDGE, Math.min(at.x, view.width - menu.width - EDGE));
  const lowest = Math.max(EDGE, view.height - menu.height - EDGE);
  const above = at.y - menu.height - 24;
  const below = Math.max(EDGE, at.y + 4);
  const top = below <= lowest ? below : above >= EDGE ? above : lowest;
  return { left, top };
}
