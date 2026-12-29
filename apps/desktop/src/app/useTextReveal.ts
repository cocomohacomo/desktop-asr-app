import type { DocumentView } from "@desktop-asr/contract";
import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import { highlightRegistry } from "../components/FindBar.tsx";
import { addedSegments, createReveal } from "./textReveal.ts";

/** 途中の文字が消えてから、この間に届いた確定は続きとみなす（ミリ秒）。 */
const PARTIAL_KEPT_MS = 1500;

/** いま（または直前まで）途中の文字として出していたもの。 */
export interface ShownPartials {
  texts: string[];
  at: number;
}

/**
 * 認識が足した発話の文字を、先頭から流れるように出す（UX-15）。`rate` が 0 ならすぐ全部出す。
 * 途中の文字として出ていた分は、もう一度流さない。
 */
export function useTextReveal({
  document,
  active,
  rate,
  partials,
  hostOf,
  onTip,
}: {
  document: DocumentView | null;
  /** 認識が進んでいる（録音・文字起こし中）。 */
  active: boolean;
  rate: number;
  /** 途中の文字を出さない画面では省く。 */
  partials?: RefObject<ShownPartials>;
  /** 発話の文字の要素の探し方（既定は本文）。 */
  hostOf?: (id: string) => HTMLElement | null;
  /** いま出している文字の範囲（出し終えたら null）。画面を送るのに使う。 */
  onTip?: (tip: Range | null) => void;
}) {
  const latestTip = useRef(onTip);
  latestTip.current = onTip;
  const before = useRef(document);
  const wasActive = useRef(active);
  const reveal = useRef<ReturnType<typeof createReveal> | null>(null);
  reveal.current ??= createReveal(
    highlightRegistry(),
    hostOf,
    onTip && ((tip) => latestTip.current?.(tip)),
  );
  useLayoutEffect(() => {
    // 認識の終わりと最後の発話は、同じ描画で届くことがある。
    const added = active || wasActive.current ? addedSegments(before.current, document) : [];
    wasActive.current = active;
    before.current = document;
    if (added.length === 0) return;
    const kept = partials?.current;
    const recent = kept && performance.now() - kept.at < PARTIAL_KEPT_MS ? kept.texts : [];
    if (partials && recent.length > 0) partials.current = { texts: [], at: 0 };
    reveal.current?.add(added, recent, rate);
  }, [document, active, rate, partials]);
  useEffect(() => {
    if (rate <= 0) reveal.current?.finish();
  }, [rate]);
  useEffect(() => () => reveal.current?.finish(), []);
}
