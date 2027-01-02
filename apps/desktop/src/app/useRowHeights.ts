import { useEffect, type RefObject } from "react";
import { isSkipped, ROW_GROUP_ATTR } from "./rowGroups.ts";

/** 1 回に測る時間の上限（ms）。入力や再生のコマを落とさない長さにする。 */
const BUDGET_MS = 6;
/** 最後にスクロールしてから、測り始めるまで（ms）。 */
const SCROLL_QUIET_MS = 120;
const GROUPS = `[${ROW_GROUP_ATTR}]`;

/** 測った高さを、見えていない間の高さとして使う。 */
function remember(group: HTMLElement, height: number) {
  const value = `${height.toFixed(2)}px`;
  if (group.style.containIntrinsicBlockSize !== value) {
    group.style.containIntrinsicBlockSize = value;
  }
}

/** 配置を省かずに置く（と、元に戻す）。余白のまとめ方が変わらないよう、囲いは省くときと同じにする。 */
function layOut(group: HTMLElement, on: boolean) {
  group.style.contentVisibility = on ? "visible" : "";
  group.style.contain = on ? "layout style" : "";
}

/** 見えている最初の発話と、その画面での高さ。ここを動かさずに上の高さを直す。 */
function anchorOf(body: HTMLElement) {
  const view = body.getBoundingClientRect();
  const x = view.left + view.width / 2;
  for (const y of [8, 40, 80, 160, 300]) {
    const el = window.document
      .elementFromPoint?.(x, view.top + y)
      ?.closest<HTMLElement>("[data-segment], [data-paragraph]");
    if (el && body.contains(el)) return { el, top: el.getBoundingClientRect().top };
  }
  return null;
}

/**
 * 見えていない段落のまとまりの高さを、見当ではなく実際の高さにしておく。
 *
 * 見当のままだと、スクロールして初めて出たときに高さが変わり、本文が跳ぶ。Chromium はブラウザが
 * スクロール位置を合わせ直すが、WebKitGTK（Linux）にはその仕組み（overflow-anchor）が無い。
 * そこで、手の空いたときに少しずつ配置して測り、本文の見えている所は動かさずに高さを直す。
 */
export function useRowHeights(bodyRef: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const body = bodyRef.current;
    if (!body || typeof ResizeObserver === "undefined") return undefined;
    const native = window.CSS?.supports?.("overflow-anchor", "auto") ?? false;
    const pending = new Set<HTMLElement>();
    let timer = 0;
    let scrolledAt = -Infinity;
    let width = body.clientWidth;

    const keepAnchor = (change: () => void) => {
      const anchor = native || body.scrollTop <= 0 ? null : anchorOf(body);
      change();
      if (!anchor) return;
      const shift = anchor.el.getBoundingClientRect().top - anchor.top;
      if (Math.abs(shift) >= 0.5) body.scrollTop += shift;
    };

    const measure = (group: HTMLElement) => {
      const outer = group.parentElement?.closest<HTMLElement>(GROUPS);
      if (outer) layOut(outer, true);
      layOut(group, true);
      remember(group, group.getBoundingClientRect().height);
      layOut(group, false);
      if (outer) {
        remember(outer, outer.getBoundingClientRect().height);
        layOut(outer, false);
      }
    };

    const run = () => {
      timer = 0;
      const wait = scrolledAt + SCROLL_QUIET_MS - performance.now();
      if (wait > 0) return schedule(wait);
      keepAnchor(() => {
        const until = performance.now() + BUDGET_MS;
        for (const group of pending) {
          pending.delete(group);
          if (group.isConnected) measure(group);
          if (performance.now() > until) break;
        }
      });
      if (pending.size > 0) schedule(0);
      return undefined;
    };
    const schedule = (delay: number) => {
      if (!timer) timer = window.setTimeout(run, delay);
    };
    const add = (group: HTMLElement) => {
      // 行のまとまりがある段落は、その行のまとまりを測れば外の高さも決まる。
      const inner = group.querySelectorAll<HTMLElement>(GROUPS);
      for (const each of inner.length > 0 ? inner : [group]) pending.add(each);
    };

    // 出ているまとまりの高さは、変わるたびに覚え直す（出ていない間は、覚えた高さがそのまま届く）。
    const sizes = new ResizeObserver((entries) => {
      for (const { target, contentRect } of entries) {
        if (target === body) {
          if (body.clientWidth === width) continue;
          width = body.clientWidth;
          for (const group of body.querySelectorAll<HTMLElement>(GROUPS)) add(group);
          schedule(SCROLL_QUIET_MS);
        } else if (contentRect.height > 0) remember(target as HTMLElement, contentRect.height);
      }
    });
    const watch = (root: HTMLElement) => {
      const groups = [...root.querySelectorAll<HTMLElement>(GROUPS)];
      if (root.matches(GROUPS)) groups.push(root);
      for (const group of groups) {
        sizes.observe(group);
        add(group);
      }
    };
    const changes = new MutationObserver((records) => {
      for (const { target, addedNodes } of records) {
        for (const node of addedNodes) if (node instanceof HTMLElement) watch(node);
        const at = target instanceof HTMLElement ? target : target.parentElement;
        const group = at?.closest<HTMLElement>(GROUPS);
        if (group && isSkipped(group)) add(group);
      }
      if (pending.size > 0) schedule(0);
    });
    const onScroll = () => {
      scrolledAt = performance.now();
    };

    sizes.observe(body);
    watch(body);
    changes.observe(body, { childList: true, characterData: true, subtree: true });
    body.addEventListener("scroll", onScroll, { passive: true });
    schedule(0);
    return () => {
      window.clearTimeout(timer);
      sizes.disconnect();
      changes.disconnect();
      body.removeEventListener("scroll", onScroll);
    };
  }, [bodyRef]);
}
