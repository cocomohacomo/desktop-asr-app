import {
  useCallback,
  useEffect,
  useRef,
  type KeyboardEvent,
  type MouseEvent,
  type RefObject,
} from "react";
import {
  hostOf,
  hostTexts,
  moveCaret,
  segmentHosts,
  separated,
  textPointNear,
  type DomPoint, revealCaret } from "./bodyCaret.ts";
import { caretMove } from "./editKeyPolicy.ts";
import { moveCaretVertically, verticalTarget, type CaretGoal } from "./verticalCaret.ts";

const WAS_EDITABLE = "data-was-editable";

type Point = DomPoint;

/** 本文の文字の入ったテキストノード（話者名などの飾りを除く）。 */
function textNodes(root: HTMLElement): Text[] {
  return segmentHosts(root).flatMap(hostTexts);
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

/**
 * 発話をまたぐ範囲選択（UX-04）。
 *
 * 発話ごとに編集欄が分かれていると、ブラウザは選択を 1 つの編集欄に閉じ込める。
 * 選択が別の発話（か、発話の途中から始まる別の段落）へ伸びたときだけ、全発話を一時的に編集不可にして本文（body）に
 * フォーカスを移し、普通の文章として選択を伸ばす。入力・削除・貼り付け・変換は
 * 本文側の処理（Transcript の onBodyKeyDown・隠し欄）が 1 操作で置き換える。
 * クリック・矢印キー（Shift なし）・選択が空になったら編集欄に戻す。
 */
export function useCrossSelection(bodyRef: RefObject<HTMLElement | null>) {
  const cross = useRef(false);
  const drag = useRef<Point | null>(null);
  /** ドラッグ中のポインターの位置。 */
  const pointer = useRef<{ x: number; y: number } | null>(null);
  const goal = useRef<CaretGoal>({ x: null });

  const hosts = () => (bodyRef.current ? segmentHosts(bodyRef.current) : []);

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

  /** 選択を [anchor, focus] にして、発話か段落をまたぐなら本文側の選択に切り替える。 */
  const select = useCallback(
    (anchor: Point, focus: Point) => {
      const selection = bodyRef.current?.ownerDocument.getSelection();
      if (!selection) return;
      if (separated(anchor, focus)) enter();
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

  /** 編集できるかが変わった（保存の始まり・終わり）: 発話をまたぐ選択を保ったまま合わせる。 */
  const syncEditable = useCallback(
    (readOnly: boolean) => {
      for (const host of hosts()) host.removeAttribute(WAS_EDITABLE);
      if (!cross.current || readOnly) return;
      cross.current = false;
      enter();
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [enter],
  );

  /**
   * 本文で押したとき: 本文側の選択を解き、ドラッグの起点を覚える。
   * Shift を押していれば、いまの選択の起点から押した所まで選ぶ（発話をまたいでよい）。
   */
  const onMouseDownCapture = useCallback(
    (event: MouseEvent) => {
      // 右クリックは、選んだ範囲の上かどうかを見てから決める（本文のメニュー）。
      if (event.button === 2) return;
      const body = bodyRef.current;
      const wasCross = cross.current;
      const selection = body?.ownerDocument.getSelection();
      const anchor =
        selection?.anchorNode && body?.contains(selection.anchorNode) && hostOf(selection.anchorNode)
          ? { node: selection.anchorNode, offset: selection.anchorOffset }
          : null;
      drag.current = null;
      pointer.current = null;
      const onText = event.button === 0 && hostOf(event.target as Node);
      const point = onText && body ? textPointNear(body, event.clientX, event.clientY) : null;
      if (event.button === 0 || !onText) exit();
      if (!point) return;
      if (!event.shiftKey) {
        // 選んである文字の上で押したら、範囲選択ではなく文字のドラッグ（移動）。
        const onSelected =
          !wasCross &&
          selection?.isCollapsed === false &&
          selection.getRangeAt(0).isPointInRange(point.node, point.offset);
        if (!onSelected) drag.current = point;
        return;
      }
      if (!anchor) return;
      const host = hostOf(point.node);
      // 同じ発話の同じ段落の中なら、ブラウザの Shift+クリックに任せる。
      if (!wasCross && !separated(anchor, point)) return;
      event.preventDefault();
      if (host === hostOf(anchor.node)) host?.focus({ preventScroll: true });
      select(anchor, point);
      drag.current = anchor;
    },
    [bodyRef, exit, select],
  );

  useEffect(() => {
    const body = bodyRef.current;
    if (!body) return;
    const doc = body.ownerDocument;
    let frame = 0;
    /** ドラッグの先まで選択を伸ばす。動いたら true。 */
    const extendTo = (x: number, y: number) => {
      const anchor = drag.current;
      if (!anchor) return false;
      const point = textPointNear(body, x, y);
      if (!point) return false;
      if (!cross.current && !separated(anchor, point)) return false;
      select(anchor, point);
      return true;
    };
    /** 本文の上下の端より外へドラッグしている間、画面を送りながら選択を伸ばす。 */
    const autoScroll = () => {
      frame = 0;
      const at = pointer.current;
      if (!drag.current || !at || !cross.current) return;
      const box = body.getBoundingClientRect();
      const over = at.y < box.top ? at.y - box.top : at.y > box.bottom ? at.y - box.bottom : 0;
      if (over === 0) return;
      body.scrollTop += Math.sign(over) * Math.min(40, 4 + Math.abs(over) / 4);
      extendTo(at.x, at.y);
      frame = requestAnimationFrame(autoScroll);
    };
    const onMove = (event: globalThis.MouseEvent) => {
      if (!drag.current || (event.buttons & 1) === 0) return;
      pointer.current = { x: event.clientX, y: event.clientY };
      if (extendTo(event.clientX, event.clientY)) event.preventDefault();
      if (!frame) frame = requestAnimationFrame(autoScroll);
    };
    // ドラッグ中にホイールで動かしたら、ポインターの下まで選択を合わせる。
    const onScroll = () => {
      if (drag.current && pointer.current && cross.current && !frame) {
        extendTo(pointer.current.x, pointer.current.y);
      }
    };
    const onUp = () => {
      drag.current = null;
      pointer.current = null;
    };
    // 範囲を伸ばした直後の文字の上から動かすと、ブラウザが文字のドラッグを始めて選択が止まる。
    const onDragStart = (event: Event) => {
      if (drag.current) event.preventDefault();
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
      if (!a || !f || !body.contains(a) || !body.contains(f)) return;
      const anchor = { node: selection.anchorNode, offset: selection.anchorOffset };
      const focus = { node: selection.focusNode, offset: selection.focusOffset };
      if (separated(anchor, focus)) select(anchor, focus);
    };
    doc.addEventListener("mousemove", onMove);
    doc.addEventListener("mouseup", onUp);
    body.addEventListener("scroll", onScroll);
    body.addEventListener("dragstart", onDragStart);
    doc.addEventListener("selectionchange", onSelectionChange);
    return () => {
      doc.removeEventListener("mousemove", onMove);
      doc.removeEventListener("mouseup", onUp);
      body.removeEventListener("scroll", onScroll);
      body.removeEventListener("dragstart", onDragStart);
      cancelAnimationFrame(frame);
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
      if (host && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
        goal.current.x = null;
        moveCaretVertically(host, toStart ? -1 : 1, false, goal.current);
      }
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
        revealCaret(body);
      }
      return true;
    },
    [bodyRef, select],
  );

  /**
   * 本文側の選択中の Home/End・Ctrl+矢印・PageUp/Down: 選択の動く端からキャレットを動かす。
   * Shift なら起点を保って選択を伸ばし、なければ編集欄に戻す。処理したら true。
   */
  const moveOnKey = useCallback(
    (event: KeyboardEvent): boolean => {
      if (!cross.current) return false;
      const move = caretMove(event);
      const body = bodyRef.current;
      const selection = body?.ownerDocument.getSelection();
      if (!move || !body || !selection?.anchorNode || !selection.focusNode) return false;
      event.preventDefault();
      const anchor = { node: selection.anchorNode, offset: selection.anchorOffset };
      const goalX = goal.current.x;
      exit();
      goal.current.x = goalX;
      moveCaret(body, move, goal.current);
      if (event.shiftKey && selection.focusNode) {
        select(anchor, { node: selection.focusNode, offset: selection.focusOffset });
      }
      return true;
    },
    [bodyRef, exit, select],
  );

  return {
    onMouseDownCapture,
    moveOnKey,
    syncEditable,
    collapseOnKey,
    extendOnKey,
    exit,
    select,
    isCross: () => cross.current,
  };
}

export type CrossSelection = ReturnType<typeof useCrossSelection>;

/** 発話をまたぐ選択を置く関数。 */
export type CrossSelect = CrossSelection["select"];
