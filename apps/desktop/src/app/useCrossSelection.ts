import {
  useCallback,
  useEffect,
  useRef,
  type KeyboardEvent,
  type MouseEvent,
  type RefObject,
} from "react";
import { NON_TEXT_ATTR, SEGMENT_TEXT_ATTR } from "./documentSelection.ts";
import { verticalTarget, type CaretGoal } from "./verticalCaret.ts";

const WAS_EDITABLE = "data-was-editable";

interface Point {
  node: Node;
  offset: number;
}

function hostOf(node: Node | null): HTMLElement | null {
  const el = node instanceof Element ? node : node?.parentElement;
  return el?.closest<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`) ?? null;
}

/** 画面上の位置にある文字境界（Chromium は caretRangeFromPoint）。 */
function pointAt(doc: Document, x: number, y: number): Point | null {
  const withPosition = doc as Document & {
    caretPositionFromPoint?: (
      x: number,
      y: number,
    ) => { offsetNode: Node; offset: number } | null;
  };
  const position = withPosition.caretPositionFromPoint?.(x, y);
  if (position) return { node: position.offsetNode, offset: position.offset };
  const range = doc.caretRangeFromPoint?.(x, y);
  return range ? { node: range.startContainer, offset: range.startOffset } : null;
}

/** 本文の文字の入ったテキストノード（話者名などの飾りを除く）。 */
function textNodes(root: HTMLElement): Text[] {
  const out: Text[] = [];
  for (const host of root.querySelectorAll<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`)) {
    const walker = root.ownerDocument.createTreeWalker(host, NodeFilter.SHOW_TEXT);
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      if ((n as Text).length > 0 && !inNonText(n)) out.push(n as Text);
    }
  }
  return out;
}

/** 本文の文字境界を 1 文字ずつ進める・戻す（発話の境目は 1 つの位置とみなす）。 */
export function stepPoint(
  nodes: readonly Text[],
  point: Point,
  direction: -1 | 1,
): Point | null {
  let index = nodes.indexOf(point.node as Text);
  let offset = point.offset;
  if (index < 0) {
    // 要素の位置（発話の端など）は、そこにあるテキストの端に読み替える。
    const el = point.node;
    const inside = nodes.findIndex((n) => el.contains(n));
    if (inside < 0) return null;
    const last = nodes.findLastIndex((n) => el.contains(n));
    index = offset === 0 ? inside : last;
    offset = offset === 0 ? 0 : nodes[last]!.length;
  }
  const node = nodes[index]!;
  const next = offset + direction;
  if (next >= 0 && next <= node.length) {
    // サロゲートペアの間では止まらない。
    const code = node.data.charCodeAt(Math.min(next, node.length - 1));
    const inPair = next > 0 && next < node.length && code >= 0xdc00 && code <= 0xdfff;
    return { node, offset: inPair ? next + direction : next };
  }
  const neighbor = nodes[index + direction];
  if (!neighbor) return null;
  return direction > 0
    ? { node: neighbor, offset: Math.min(1, neighbor.length) }
    : { node: neighbor, offset: Math.max(0, neighbor.length - 1) };
}

function inNonText(node: Node): boolean {
  const el = node instanceof Element ? node : node.parentElement;
  return Boolean(el?.closest(`[${NON_TEXT_ATTR}]`));
}

/**
 * 発話をまたぐ範囲選択（UX-04）。
 *
 * 発話ごとに編集欄が分かれていると、ブラウザは選択を 1 つの編集欄に閉じ込める。
 * 選択が別の発話へ伸びたときだけ、全発話を一時的に編集不可にして本文（body）に
 * フォーカスを移し、普通の文章として選択を伸ばす。入力・削除・貼り付け・変換は
 * 本文側の処理（Transcript の onBodyKeyDown・隠し欄）が 1 操作で置き換える。
 * クリック・矢印キー（Shift なし）・選択が空になったら編集欄に戻す。
 */
export function useCrossSelection(bodyRef: RefObject<HTMLElement | null>) {
  const cross = useRef(false);
  const drag = useRef<Point | null>(null);
  const goal = useRef<CaretGoal>({ x: null });

  const hosts = () => [
    ...(bodyRef.current?.querySelectorAll<HTMLElement>(
      `[${SEGMENT_TEXT_ATTR}]`,
    ) ?? []),
  ];

  const enter = useCallback(() => {
    if (cross.current) return;
    cross.current = true;
    for (const host of hosts()) {
      if (!host.isContentEditable) continue;
      host.setAttribute(WAS_EDITABLE, "");
      host.contentEditable = "false";
    }
    bodyRef.current?.setAttribute("data-cross-selection", "");
    bodyRef.current?.focus({ preventScroll: true });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [bodyRef]);

  const exit = useCallback(() => {
    if (!cross.current) return;
    cross.current = false;
    goal.current.x = null;
    for (const host of hosts()) {
      if (!host.hasAttribute(WAS_EDITABLE)) continue;
      host.removeAttribute(WAS_EDITABLE);
      host.contentEditable = "true";
    }
    bodyRef.current?.removeAttribute("data-cross-selection");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [bodyRef]);

  /** 選択を [anchor, focus] にして、発話をまたぐなら本文側の選択に切り替える。 */
  const select = useCallback(
    (anchor: Point, focus: Point) => {
      const selection = bodyRef.current?.ownerDocument.getSelection();
      if (!selection) return;
      if (hostOf(anchor.node) !== hostOf(focus.node)) enter();
      try {
        selection.setBaseAndExtent(
          anchor.node,
          anchor.offset,
          focus.node,
          focus.offset,
        );
      } catch {
        // 位置が消えた（再描画された）ときは何もしない。
      }
    },
    [bodyRef, enter],
  );

  /** 本文で押したとき: 本文側の選択を解き、ドラッグの起点を覚える。 */
  const onMouseDownCapture = useCallback(
    (event: MouseEvent) => {
      exit();
      drag.current = null;
      if (event.button !== 0 || event.shiftKey) return;
      if (!hostOf(event.target as Node)) return;
      const point = pointAt(event.currentTarget.ownerDocument, event.clientX, event.clientY);
      if (!point || inNonText(point.node) || !hostOf(point.node)) return;
      drag.current = point;
    },
    [exit],
  );

  useEffect(() => {
    const body = bodyRef.current;
    if (!body) return;
    const doc = body.ownerDocument;
    const onMove = (event: globalThis.MouseEvent) => {
      const anchor = drag.current;
      if (!anchor || (event.buttons & 1) === 0) return;
      const point = pointAt(doc, event.clientX, event.clientY);
      if (!point || inNonText(point.node) || !hostOf(point.node)) return;
      if (!body.contains(point.node)) return;
      if (!cross.current && hostOf(point.node) === hostOf(anchor.node)) return;
      event.preventDefault();
      select(anchor, point);
    };
    const onUp = () => {
      drag.current = null;
    };
    const onSelectionChange = () => {
      const selection = doc.getSelection();
      if (!selection) return;
      if (cross.current) {
        if (selection.isCollapsed || !body.contains(selection.focusNode)) {
          exit();
        }
        return;
      }
      // Shift+上下などで選択が別の発話へ伸びた（verticalCaret の extend）。
      if (selection.isCollapsed || !selection.anchorNode || !selection.focusNode) {
        return;
      }
      const a = hostOf(selection.anchorNode);
      const f = hostOf(selection.focusNode);
      if (a && f && a !== f && body.contains(a) && body.contains(f)) {
        select(
          { node: selection.anchorNode, offset: selection.anchorOffset },
          { node: selection.focusNode, offset: selection.focusOffset },
        );
      }
    };
    doc.addEventListener("mousemove", onMove);
    doc.addEventListener("mouseup", onUp);
    doc.addEventListener("selectionchange", onSelectionChange);
    return () => {
      doc.removeEventListener("mousemove", onMove);
      doc.removeEventListener("mouseup", onUp);
      doc.removeEventListener("selectionchange", onSelectionChange);
    };
  }, [bodyRef, exit, select]);

  /**
   * 本文側の選択中に Shift なしの矢印・Esc を押した: 選択の端（矢印の向き）へ
   * キャレットを置いて編集欄に戻す。処理したら true。
   */
  const collapseOnKey = useCallback(
    (event: KeyboardEvent): boolean => {
      if (!cross.current || event.shiftKey) return false;
      const arrows = ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"];
      if (!arrows.includes(event.key) && event.key !== "Escape") return false;
      const selection = event.currentTarget.ownerDocument.getSelection();
      if (!selection?.rangeCount) {
        exit();
        return true;
      }
      const range = selection.getRangeAt(0);
      const toStart = event.key === "ArrowLeft" || event.key === "ArrowUp";
      const node = toStart ? range.startContainer : range.endContainer;
      const offset = toStart ? range.startOffset : range.endOffset;
      event.preventDefault();
      exit();
      const host = hostOf(node);
      host?.focus({ preventScroll: true });
      selection.collapse(node, offset);
      return true;
    },
    [exit],
  );

  /**
   * 本文側の選択中の Shift+矢印: 選択の端を 1 文字・1 行伸ばす（ブラウザ任せにすると
   * 起点が発話の端へ寄るため自前で動かす）。処理したら true。
   */
  const extendOnKey = useCallback(
    (event: KeyboardEvent): boolean => {
      if (!cross.current || !event.shiftKey) return false;
      if (event.ctrlKey || event.metaKey || event.altKey) return false;
      const body = bodyRef.current;
      const selection = body?.ownerDocument.getSelection();
      if (!body || !selection?.anchorNode || !selection.focusNode) return false;
      const anchor = { node: selection.anchorNode, offset: selection.anchorOffset };
      const focus = { node: selection.focusNode, offset: selection.focusOffset };
      let next: Point | null = null;
      if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
        goal.current.x = null;
        next = stepPoint(textNodes(body), focus, event.key === "ArrowLeft" ? -1 : 1);
      } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
        const host = hostOf(focus.node);
        if (host) {
          next = verticalTarget(
            host,
            focus.node,
            focus.offset,
            event.key === "ArrowUp" ? -1 : 1,
            goal.current,
          );
        }
      } else {
        return false;
      }
      event.preventDefault();
      if (next) {
        select(anchor, next);
        const el = next.node instanceof Element ? next.node : next.node.parentElement;
        el?.scrollIntoView({ block: "nearest", inline: "nearest" });
      }
      return true;
    },
    [bodyRef, select],
  );

  return {
    onMouseDownCapture,
    collapseOnKey,
    extendOnKey,
    exit,
    select,
    isCross: () => cross.current,
  };
}
