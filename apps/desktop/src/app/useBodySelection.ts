import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import { hostOf, placeCaretAt } from "./bodyCaret.ts";
import {
  SEGMENT_TEXT_ATTR,
  domPointIn,
  pointFromDom,
  selectionPoints,
  type BodySelection,
  type SegmentPoint,
} from "./documentSelection.ts";
import type { CrossSelection } from "./useCrossSelection.ts";

/** 本文の選択・キャレットを発話と文字の位置で覚え、描き直しや保存の後に戻す。 */
export function useBodySelection({
  bodyRef,
  crossSelection,
  readOnly,
  holding,
}: {
  bodyRef: RefObject<HTMLElement | null>;
  crossSelection: CrossSelection;
  readOnly: boolean;
  /** 文書の操作の結果を待っている（その間はキャレットを戻さない）。 */
  holding: RefObject<boolean>;
}) {
  const textHost = (segmentId: string) =>
    bodyRef.current?.querySelector<HTMLElement>(
      `[${SEGMENT_TEXT_ATTR}="${CSS.escape(segmentId)}"]`,
    ) ?? null;

  /** 選択（発話をまたいでもよい）を戻し、本文にフォーカスを置く。発話が無くなっていれば本文だけ。 */
  const restorePoints = (points: BodySelection) => {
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
  const lostHost = useRef<Element | null>(null);
  useEffect(() => {
    const root = bodyRef.current;
    if (!root) return;
    const onSelection = () => {
      const selection = window.getSelection();
      if (!selection?.focusNode || !selection.isCollapsed) return;
      if (!root.contains(selection.focusNode)) return;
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
    if (!lost) return;
    lostHost.current = null;
    if (holding.current) return;
    const point = lastCaret.current;
    const active = window.document.activeElement;
    if (lost.isConnected || !point) return;
    if (active && active !== window.document.body) return;
    const host = textHost(point.segmentId);
    if (host) placeCaretAt(host, point.codeUnit, point.after);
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

  return { textHost, restorePoints, lastCaret };
}
