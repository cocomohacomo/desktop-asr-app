import { useEffect, useRef, type RefObject, type TextareaHTMLAttributes } from "react";
import { placeCaretAt, revealCaret } from "./bodyCaret.ts";
import {
  selectionPoints,
  type BodySelection,
  type BodySpan,
  type SegmentPoint,
} from "./documentSelection.ts";
import { heldOperation, waitForCompositionEnd } from "./heldOperation.ts";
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

const COMPOSITION_WAIT_LIMIT_MS = 5_000;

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
  /** 隠し欄で変換している間は true。終わったら compositionDone を呼ぶ。 */
  const proxyComposing = useRef(false);
  const compositionDone = useRef<(() => void) | null>(null);
  const ignoreLateCompositionEnd = useRef(false);
  /** 名前欄が開くのを待っている（その間の入力も隠し欄に溜める）。 */
  const nameOpening = useRef(false);
  const imeSpanRef = useRef<StartedSpan | null>(null);

  const settleCompositionWait = () => {
    proxyComposing.current = false;
    const done = compositionDone.current;
    compositionDone.current = null;
    done?.();
  };

  // 画面が外れたときも待ち Promise を解き、holding が残らないようにする。
  useEffect(() => () => {
    proxyComposing.current = false;
    const done = compositionDone.current;
    compositionDone.current = null;
    done?.();
  }, []);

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
    const result = await heldOperation(holding, op, () =>
      waitForCompositionEnd(
        () => proxyComposing.current,
        () =>
          new Promise<void>((resolve) => {
            compositionDone.current = resolve;
          }),
        () => {
          proxyComposing.current = false;
          compositionDone.current = null;
          imeSpanRef.current = null;
          ignoreLateCompositionEnd.current = true;
        },
        COMPOSITION_WAIT_LIMIT_MS,
      ),
    );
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

  const proxyProps: TextareaHTMLAttributes<HTMLTextAreaElement> = {
    onCompositionStart: () => {
      ignoreLateCompositionEnd.current = false;
      proxyComposing.current = true;
    },
    onCompositionEnd: (e) => {
      if (ignoreLateCompositionEnd.current) {
        ignoreLateCompositionEnd.current = false;
        return;
      }
      proxyComposing.current = false;
      compositionDone.current?.();
      compositionDone.current = null;
      if (!holding.current && !nameOpening.current) finishIme(e.currentTarget.value);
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
      // blur では compositionend が省かれる WebView もあるため、保留中の操作を解く。
      settleCompositionWait();
      nameOpening.current = false;
      imeSpanRef.current = null;
    },
  };

  return { withCaret, startComposition, takeTyped, imeRef, proxyProps };
}
