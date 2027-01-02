import type { DocumentView } from "@desktop-asr/contract";
import { useLayoutEffect, useRef, type RefObject } from "react";

/** いまの文書と、コマンドの結果が画面に届くのを待つ処理。 */
export interface DocumentUpdates {
  /** 最後に受け取った文書。 */
  docRef: RefObject<DocumentView | null>;
  /** 条件に合う文書が描き終わるまで待つ（届かなければ `limit` ミリ秒、既定 1.5 秒でいまの文書を返す）。 */
  waitDocument: (ready: (doc: DocumentView) => boolean, limit?: number) => Promise<DocumentView | null>;
  /** ids のどれかが変わる（消える・中身が替わる）まで待つ。 */
  waitChanged: (before: DocumentView, ids: readonly string[], limit?: number) => Promise<DocumentView | null>;
}

export function useDocumentUpdates(document: DocumentView | null): DocumentUpdates {
  const docRef = useRef(document);
  docRef.current = document;
  /** 描き終わった文書を待つ処理。コマンドの結果は文書の更新で届き、発話の要素はその後にできる。 */
  const waiters = useRef(new Set<(doc: DocumentView | null) => void>()).current;
  useLayoutEffect(() => {
    for (const check of [...waiters]) check(document);
  }, [document, waiters]);
  const waitDocument = (ready: (doc: DocumentView) => boolean, limit = 1500) =>
    new Promise<DocumentView | null>((resolve) => {
      const finish = () => {
        window.clearTimeout(timer);
        waiters.delete(check);
        resolve(docRef.current);
      };
      const check = (doc: DocumentView | null) => {
        if (doc && ready(doc)) finish();
      };
      const timer = window.setTimeout(finish, limit);
      waiters.add(check);
      check(shownDocument.current);
    });
  const shownDocument = useRef(document);
  useLayoutEffect(() => {
    shownDocument.current = document;
  });
  /** ids のどれかが変わる（消える・中身が替わる）まで待つ。変わらない発話は同じオブジェクトのまま届く。 */
  const waitChanged = (before: DocumentView, ids: readonly string[], limit?: number) => {
    const wanted = new Set(ids);
    const old = before.segments.filter((s) => wanted.has(s.id));
    return waitDocument((doc) => {
      const now = new Set(doc.segments);
      return old.some((s) => !now.has(s));
    }, limit);
  };
  return { docRef, waitDocument, waitChanged };
}
