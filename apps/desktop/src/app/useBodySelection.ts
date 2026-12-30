import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import type { SegmentView } from "@desktop-asr/contract";
import { hostOf, placeCaretAt, revealCaret } from "./bodyCaret.ts";
import { carriedSelection, useReplacements } from "./carriedCaret.ts";
import {
  SEGMENT_TEXT_ATTR,
  domPointIn,
  pointFromDom,
  selectionPoints,
  type BodySelection,
  type SegmentPoint,
} from "./documentSelection.ts";
import type { CrossSelection } from "./useCrossSelection.ts";

/** ホームなどほかの画面へ移る前の、選択と見ていた所。戻ったら続きから直せるようにする。 */
let left: {
  segments: readonly SegmentView[];
  selection: BodySelection;
  scrollTop: number;
  /** キャレットが見えていた。 */
  visible: boolean;
} | null = null;

/** キャレットが本文の見えている範囲にあるか。 */
function caretVisible(body: HTMLElement): boolean {
  const range = window.getSelection()?.rangeCount ? window.getSelection()!.getRangeAt(0) : null;
  const rect = range?.getClientRects()[0] ?? hostOf(range?.startContainer ?? null)?.getBoundingClientRect();
  const box = body.getBoundingClientRect();
  return Boolean(rect && rect.bottom > box.top && rect.top < box.bottom);
}

/** 本文の選択・キャレットを発話と文字の位置で覚え、描き直しや保存の後に戻す。 */
export function useBodySelection({
  bodyRef,
  crossSelection,
  segments,
  readOnly,
  holding,
}: {
  bodyRef: RefObject<HTMLElement | null>;
  crossSelection: CrossSelection;
  segments: readonly SegmentView[] | undefined;
  readOnly: boolean;
  /** 文書の操作の結果を待っている（その間はキャレットを戻さない）。 */
  holding: RefObject<boolean>;
}) {
  const textHost = (segmentId: string) =>
    bodyRef.current?.querySelector<HTMLElement>(
      `[${SEGMENT_TEXT_ATTR}="${CSS.escape(segmentId)}"]`,
    ) ?? null;

  const replacements = useReplacements(segments);
  /** 覚えておいた選択を、今の文書での同じ文字の所にする（再認識・結合・分割では発話ごと差し替わる）。 */
  const carry = (points: BodySelection) =>
    carriedSelection(replacements.current, points, segments ?? []);

  /** 選択（発話をまたいでもよい）を戻し、本文にフォーカスを置く。発話が無くなっていれば本文だけ。 */
  const restorePoints = (saved: BodySelection) => {
    const points = carry(saved) ?? saved;
    const anchorHost = textHost(points.anchor.segmentId);
    const focusHost = textHost(points.focus.segmentId);
    if (!focusHost) {
      bodyRef.current?.focus({ preventScroll: true });
      return;
    }
    if (!anchorHost) {
      placeCaretAt(focusHost, points.focus.codeUnit, points.focus.after);
      return;
    }
    if (anchorHost === focusHost) focusHost.focus({ preventScroll: true });
    crossSelection.select(
      domPointIn(anchorHost, points.anchor.codeUnit, points.anchor.after),
      domPointIn(focusHost, points.focus.codeUnit, points.focus.after),
    );
  };

  // 話者の変更などで発話が別の段落へ移ると、その要素は作り直されてフォーカスが外れる。
  // 直前のキャレット（発話と位置）を覚えておき、作り直された発話へ戻す。
  const lastCaret = useRef<SegmentPoint | null>(null);
  /** 本文で最後に選んでいた所（範囲選択を含む）。 */
  const lastSelection = useRef<BodySelection | null>(null);
  const lostHost = useRef<Element | null>(null);
  const shown = useRef(segments);
  shown.current = segments;
  useLayoutEffect(() => {
    const body = bodyRef.current;
    if (!body) return undefined;
    const back = left;
    left = null;
    const now = shown.current ?? [];
    const ids = new Set(now.map((s) => s.id));
    let frame = 0;
    // 発話の ID は文書ごとに違うので、同じものがあれば同じ文書。
    if (back?.segments.some((s) => ids.has(s.id))) {
      const change = { before: back.segments, after: now };
      const selection = carriedSelection([change], back.selection, now);
      const show = () => {
        body.scrollTop = back.scrollTop;
        if (back.visible) revealCaret(body, true);
      };
      if (selection) {
        lastSelection.current = selection;
        restorePoints(selection);
      }
      show();
      // 段落の高さは、描いてから決まる。
      frame = requestAnimationFrame(show);
    }
    return () => {
      cancelAnimationFrame(frame);
      if (!lastSelection.current || !shown.current) return;
      left = {
        segments: shown.current,
        selection: lastSelection.current,
        scrollTop: body.scrollTop,
        visible: caretVisible(body),
      };
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    const root = bodyRef.current;
    if (!root) return;
    const onSelection = () => {
      const selection = window.getSelection();
      if (!selection?.focusNode || !root.contains(selection.focusNode)) return;
      // フォーカスの無い間の選択（消えた発話の跡など）は、利用者が置いたものではない。
      if (root.contains(window.document.activeElement)) {
        lastSelection.current = selectionPoints() ?? lastSelection.current;
      }
      if (!selection.isCollapsed) return;
      const point = pointFromDom(selection.focusNode, selection.focusOffset);
      if (point) lastCaret.current = point;
    };
    const onFocusOut = (event: FocusEvent) => {
      if (event.relatedTarget) return;
      const target = event.target;
      if (target instanceof Element && target.hasAttribute(SEGMENT_TEXT_ATTR)) {
        lostHost.current = target;
      }
    };
    window.document.addEventListener("selectionchange", onSelection);
    root.addEventListener("focusout", onFocusOut);
    return () => {
      window.document.removeEventListener("selectionchange", onSelection);
      root.removeEventListener("focusout", onFocusOut);
    };
  }, []);
  useLayoutEffect(() => {
    const lost = lostHost.current;
    // 発話をまたぐ選択では、フォーカスは本文の枠にある。発話が差し替わったら、選び直す。
    if (!lost && crossSelection.isCross() && !holding.current && lastSelection.current) {
      const now = lastSelection.current;
      if (carry(now) !== now && window.document.activeElement === bodyRef.current) {
        crossSelection.exit();
        restorePoints(now);
      }
      return;
    }
    if (!lost) return;
    lostHost.current = null;
    if (holding.current) return;
    const active = window.document.activeElement;
    if (lost.isConnected || !lastSelection.current) return;
    if (active && active !== window.document.body) return;
    const points = carry(lastSelection.current);
    if (points && textHost(points.focus.segmentId)) restorePoints(points);
  });

  // 保存中は編集できない。終わったら、元の選択・キャレットで続きを打てるようにする。
  const beforeReadOnly = useRef<BodySelection | null>(null);
  useLayoutEffect(() => {
    const focused = Boolean(
      bodyRef.current?.contains(window.document.activeElement) &&
        (hostOf(window.document.activeElement) || crossSelection.isCross()),
    );
    crossSelection.syncEditable(readOnly);
    if (readOnly) {
      beforeReadOnly.current = focused ? selectionPoints() : null;
      return;
    }
    const points = beforeReadOnly.current;
    beforeReadOnly.current = null;
    const active = window.document.activeElement;
    if (!points || (active && active !== window.document.body && !hostOf(active))) return;
    if (!crossSelection.isCross()) restorePoints(points);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [readOnly]);

  return { textHost, restorePoints, carry, lastCaret, lastSelection };
}
