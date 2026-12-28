import type { DocumentView, TextPos } from "@desktop-asr/contract";
import { useEffect, useMemo, useRef, useSyncExternalStore } from "react";
import type { Backend } from "../backend/index.ts";
import { selectionPoints } from "./documentSelection.ts";
import { graphemeOffsetFromCodeUnit } from "./textOffsets.ts";

/** カーソル直後の文字が鳴り始める位置（サンプル）。使う部品だけが購読し、画面全体は再描画しない。 */
export interface CaretTimeStore {
  get(): number | null;
  subscribe(listener: () => void): () => void;
}

/**
 * 本文のカーソルが動くたびに、直後の文字の位置をコアに問い合わせて持つ。
 * 本文からフォーカスが外れても、最後の位置を残す。打っている途中の発話では、文書に入るまで変えない。
 */
export function useCaretTime(backend: Backend, document: DocumentView | null): CaretTimeStore {
  const docRef = useRef(document);
  docRef.current = document;
  const asked = useRef("");
  const store = useMemo(() => {
    let value: number | null = null;
    const listeners = new Set<() => void>();
    return {
      get: () => value,
      set(next: number | null) {
        if (next === value) return;
        value = next;
        for (const listener of listeners) listener();
      },
      subscribe(listener: () => void) {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
    };
  }, []);

  const locate = useRef(() => {});
  locate.current = () => {
    const caret = selectionPoints()?.focus;
    const segment = caret && docRef.current?.segments.find((s) => s.id === caret.segmentId);
    if (!segment || window.document.querySelector("[data-dirty]")) return;
    const offset = graphemeOffsetFromCodeUnit(segment.text, caret.codeUnit);
    if (offset === null) return;
    asked.current = `${segment.id}:${offset}`;
    void backend.invoke({ type: "LocateText", at: { segmentId: segment.id, offset } });
  };

  useEffect(() => {
    let frame = 0;
    const onSelection = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => locate.current());
    };
    const unsubscribe = backend.subscribe((event) => {
      // 続けて動かしたときは、最後に尋ねた位置の答えだけを使う。
      if (event.type === "TextLocated" && asked.current === `${event.at.segmentId}:${event.at.offset}`) {
        store.set(event.position);
      }
    });
    window.document.addEventListener("selectionchange", onSelection);
    return () => {
      cancelAnimationFrame(frame);
      unsubscribe();
      window.document.removeEventListener("selectionchange", onSelection);
    };
  }, [backend, store]);

  // 文字や時刻が変わったら、カーソルが同じ所でも尋ね直す。
  useEffect(() => {
    if (document) locate.current();
    else store.set(null);
  }, [document, store]);

  return store;
}

/** その文字が鳴り始める位置をコアに問い合わせる。分からなければ null。 */
export function locateText(backend: Backend, at: TextPos): Promise<number | null> {
  return new Promise((resolve) => {
    const unsubscribe = backend.subscribe((event) => {
      if (event.type !== "TextLocated") return;
      if (event.at.segmentId !== at.segmentId || event.at.offset !== at.offset) return;
      unsubscribe();
      resolve(event.position);
    });
    void backend.invoke({ type: "LocateText", at }).then((result) => {
      if (result.status === "accepted") return;
      unsubscribe();
      resolve(null);
    });
  });
}

export function useCaretPosition(store: CaretTimeStore): number | null {
  return useSyncExternalStore(store.subscribe, store.get);
}
