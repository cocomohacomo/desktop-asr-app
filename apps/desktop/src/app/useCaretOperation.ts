import { useEffect, useRef, type RefObject, type TextareaHTMLAttributes } from "react";
import { placeCaretAt, revealCaret } from "./bodyCaret.ts";
import {
  selectionPoints,
  type BodySelection,
  type BodySpan,
  type SegmentPoint,
} from "./documentSelection.ts";
import { Composition, heldOperation, plainKey } from "./heldOperation.ts";
import type { CrossSelection } from "./useCrossSelection.ts";

/** 構造を変える操作の結果: キャレットを置く所。 */
export interface OpResult extends SegmentPoint {
  /** 画面の外なら中央へ送る。 */
  center?: boolean;
  /** 位置の代わりに戻す選択。 */
  selection?: BodySelection;
  /** 区切った段落の名前欄を開く（revision は区切った後の版、back は元のキャレット）。 */
  nameEdit?: { segmentId: string; revision: number; back: SegmentPoint };
}

/** 変換を始めたときの選択範囲と、そのときの文書の版。 */
export interface StartedSpan {
  span: BodySpan;
  revision: number;
}

export type WithCaret = (op: () => Promise<OpResult | null>, typed?: string) => Promise<void>;

/**
 * 文書の構造を変える操作の間のキャレットと入力。
 * 隠し欄（textarea）が、操作を待つ間の文字と、発話をまたぐ選択への変換（UX-04）を受ける。
 */
export function useCaretOperation({
  bodyRef,
  crossSelection,
  holding,
  textHost,
  restorePoints,
  onTypedBreak,
  onNameEdit,
  onComposed,
}: {
  bodyRef: RefObject<HTMLElement | null>;
  crossSelection: CrossSelection;
  /** 文書の操作の結果を待っている（その間の入力は隠し欄に溜める）。 */
  holding: RefObject<boolean>;
  textHost: (segmentId: string) => HTMLElement | null;
  restorePoints: (points: BodySelection) => void;
  /** 待つ間に Enter が打たれていた: 改段落して、残りの文字を続ける。 */
  onTypedBreak: (rest: string) => void;
  /** 区切った段落の名前欄を開く。開かなければ false。 */
  onNameEdit: (edit: NonNullable<OpResult["nameEdit"]>) => boolean;
  /** 発話をまたぐ選択への変換が確定した。 */
  onComposed: (text: string, started: StartedSpan) => void;
}) {
  const imeRef = useRef<HTMLTextAreaElement>(null);
  /** 隠し欄での変換。 */
  const composition = useRef(new Composition()).current;
  /** 名前欄が開くのを待っている（その間の入力も隠し欄に溜める）。 */
  const nameOpening = useRef(false);
  /** 変換を始めたときの選択範囲と、そのときの文書の版。 */
  const imeSpanRef = useRef<StartedSpan | null>(null);

  // 画面が外れたら終わりの知らせは届かない。
  useEffect(() => () => composition.end(), [composition]);

  /**
   * 文書の構造を変える操作を行い、終わったらキャレットを置く。
   * 待つ間に打たれた文字（変換も）は隠し欄に溜め、キャレットの所へ入れる。
   * op がキャレットを返さなければ（何も変わらない・断られた）、元の選択に戻す。
   */
  const withCaret: WithCaret = async (op, typed = "") => {
    const proxy = imeRef.current;
    if (holding.current || !proxy) return;
    const saved = selectionPoints();
    holding.current = true;
    nameOpening.current = false;
    crossSelection.exit();
    proxy.value = typed;
    proxy.focus({ preventScroll: true });
    const result = await heldOperation(holding, op, () => composition.ended());
    // 待つ間に画面が外れた: 今フォーカスのある、別の欄に入れない。
    if (!proxy.isConnected) return;
    const text = proxy.value;
    // 名前欄が開くまでに打たれた文字は隠し欄に残し、名前欄が takeTyped で受け取る。
    if (result?.nameEdit && window.document.activeElement === proxy && !text.includes("\n")) {
      nameOpening.current = onNameEdit(result.nameEdit);
      if (nameOpening.current) return;
    }
    proxy.value = "";
    // 待つ間にほかの所へ移っていたら、キャレットを奪わない。
    if (window.document.activeElement !== proxy && text === "") return;
    const host = result && textHost(result.segmentId);
    if (result?.selection) restorePoints(result.selection);
    else if (result && host) placeCaretAt(host, result.codeUnit, result.after);
    else if (saved) restorePoints(saved);
    else bodyRef.current?.focus({ preventScroll: true });
    if (bodyRef.current) revealCaret(bodyRef.current, result?.center);
    if (text === "") return;
    const [line = "", ...rest] = text.split("\n");
    if (line) window.document.execCommand("insertText", false, line);
    if (rest.length > 0) onTypedBreak(rest.join("\n"));
  };

  /** 隠し欄に溜まっている文字を取り出す。 */
  const takeTyped = () => {
    nameOpening.current = false;
    const proxy = imeRef.current;
    const text = proxy?.value ?? "";
    if (proxy) proxy.value = "";
    return text;
  };

  const finishIme = (text: string) => {
    const started = imeSpanRef.current;
    imeSpanRef.current = null;
    const proxy = imeRef.current;
    if (proxy) proxy.value = "";
    if (started && text !== "") onComposed(text, started);
    // ほかの所（名前欄など）へ移るために変換が終わったのなら、フォーカスを奪わない。
    if (window.document.activeElement === proxy) bodyRef.current?.focus({ preventScroll: true });
  };

  /** 変換の入力を隠し欄で受け始める。 */
  const startComposition = (started: StartedSpan) => {
    const proxy = imeRef.current;
    if (!proxy) return;
    imeSpanRef.current = started;
    proxy.focus({ preventScroll: true });
  };

  /** 変換が終わった。操作を待っているのでなければ、確定した文字で選択を置き換える。 */
  const composed = (text: string) => {
    composition.end();
    if (!holding.current && !nameOpening.current) finishIme(text);
  };

  const proxyProps: TextareaHTMLAttributes<HTMLTextAreaElement> = {
    onCompositionStart: () => composition.start(),
    onCompositionEnd: (e) => composed(e.currentTarget.value),
    onKeyDown: (e) => {
      if (composition.active && plainKey(e.nativeEvent)) composed(e.currentTarget.value);
    },
    onInput: (e) => {
      if (
        !holding.current &&
        !nameOpening.current &&
        !(e.nativeEvent as InputEvent).isComposing
      ) {
        finishIme(e.currentTarget.value);
      }
    },
    onBlur: () => {
      composition.end();
      nameOpening.current = false;
      imeSpanRef.current = null;
    },
  };

  return { withCaret, startComposition, takeTyped, imeRef, proxyProps };
}
