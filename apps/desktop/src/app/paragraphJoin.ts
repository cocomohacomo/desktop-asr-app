import type { DocumentView, SegmentView } from "@desktop-asr/contract";
import { breakSide, editablePlainText, placeCaret, segmentHosts } from "./bodyCaret.ts";
import type { BodyEditContext } from "./bodyEditing.ts";
import {
  SEGMENT_TEXT_ATTR,
  paragraphsOp,
  segmentsInSpan,
  selectionPoints,
  selectionSpan,
} from "./documentSelection.ts";
import { paragraphOf } from "./paragraphs.ts";
import { graphemeOffsetFromCodeUnit } from "./textOffsets.ts";

/** 発話が掛かるチャンク（2 つ以上なら発話の結合に続けてチャンクも結合する）。 */
export function chunkIdsOf(
  doc: Pick<DocumentView, "chunks">,
  chosen: readonly Pick<SegmentView, "chunkIds">[],
): string[] {
  return doc.chunks
    .filter((chunk) => chosen.some((segment) => segment.chunkIds.includes(chunk.id)))
    .sort((a, b) => a.start - b.start)
    .map((chunk) => chunk.id);
}

/** 選んだ発話が文書の中で続いているか（離れた発話は結合できない）。 */
export function areAdjacent(
  segments: readonly Pick<SegmentView, "id">[],
  ids: ReadonlySet<string>,
): boolean {
  const first = segments.findIndex((s) => ids.has(s.id));
  const last = segments.findLastIndex((s) => ids.has(s.id));
  return first >= 0 && segments.slice(first, last + 1).every((s) => ids.has(s.id));
}

/** 段落・発話をつなげる操作。 */
export function paragraphJoin({
  names,
  readOnly,
  bodyRef,
  updates: { docRef, waitChanged },
  holding,
  withCaret,
  flushDrafts,
  send,
}: BodyEditContext) {
  /** 発話を 1 つに結合し、最初の発話の終わりだった所へキャレットを置く。 */
  const mergeSegments = async (doc: DocumentView, chosen: readonly SegmentView[]) => {
    const first = chosen[0];
    if (!first) return null;
    const ids = chosen.map((s) => s.id);
    const index = doc.segments.indexOf(first);
    const merged = await send({
      type: "MergeSegments",
      baseDocRevision: doc.docRevision,
      segmentIds: ids,
    });
    if (merged.status === "rejected") return null;
    const after = await waitChanged(doc, ids);
    const target = after?.segments[index];
    // Enter で一緒に分けたチャンクは、発話の結合で元の 1 つに戻っている。残る境目だけをつなげる。
    const chunkIds = after && target ? chunkIdsOf(after, [target]) : [];
    if (after && chunkIds.length >= 2) {
      await send({
        type: "MergeChunks",
        baseDocRevision: after.docRevision,
        chunkIds,
      });
    }
    return target ? { segmentId: target.id, codeUnit: first.text.length } : null;
  };

  /**
   * 発話か段落の先頭の Backspace（-1）・末尾の Delete（1）。
   * 発話の途中の段落の境目なら、その印だけを外す。
   * 同じ段落の中なら境目の向こうの文字を消す（1 行に続いて見える文なので）。
   * 段落の境目なら、後ろの段落を前の段落へつなげる（話者は前側。元に戻すで戻せる）。
   */
  const joinAt = (host: HTMLElement, direction: -1 | 1, word: boolean) => {
    if (readOnly || holding.current) return;
    const caret = selectionPoints()?.focus;
    if (caret && breakSide(host, caret) === (direction < 0 ? "start" : "end")) {
      void withCaret(async () => {
        if (!(await flushDrafts())) return null;
        const doc = docRef.current;
        const segment = doc?.segments.find((s) => s.id === caret.segmentId);
        const offset = graphemeOffsetFromCodeUnit(segment?.text ?? "", caret.codeUnit);
        const starts = segment?.paragraphStarts ?? [];
        if (!doc || !segment || offset === null || !starts.includes(offset)) return null;
        const result = await send({
          type: "CommitSegmentEdit",
          baseDocRevision: doc.docRevision,
          ops: [paragraphsOp(segment.id, starts.filter((at) => at !== offset))],
        });
        if (result.status === "rejected") return null;
        await waitChanged(doc, [segment.id]);
        return { segmentId: segment.id, codeUnit: caret.codeUnit };
      });
      return;
    }
    const paragraphEl = host.closest("[data-paragraph]");
    const near = paragraphEl ? segmentHosts(paragraphEl) : [];
    const step = direction < 0 ? "backward" : "forward";
    for (let i = near.indexOf(host) + direction; near[i]; i += direction) {
      const sibling = near[i]!;
      if (!sibling.isContentEditable) return;
      if (editablePlainText(sibling) === "") continue;
      placeCaret(sibling, direction < 0 ? "end" : "start");
      if (word) window.getSelection()?.modify("extend", step, "word");
      window.document.execCommand(direction < 0 || word ? "delete" : "forwardDelete");
      return;
    }
    const point = selectionPoints()?.focus;
    const segmentId = host.getAttribute(SEGMENT_TEXT_ATTR);
    if (!point || !segmentId) return;
    const empty = editablePlainText(host) === "" && near.length === 1;
    const hosts = bodyRef.current ? segmentHosts(bodyRef.current) : [];
    const neighbor = hosts[hosts.indexOf(host) + direction]?.getAttribute(SEGMENT_TEXT_ATTR);
    if (!neighbor) return;
    void withCaret(async () => {
      if (!(await flushDrafts())) return null;
      const doc = docRef.current;
      if (!doc) return null;
      // 段落の文字をすべて消した後なら、空の段落が無くなって隣へ移るだけ。
      if (empty || !doc.segments.some((s) => s.id === segmentId)) {
        const other = doc.segments.find((s) => s.id === neighbor);
        return other
          ? { segmentId: other.id, codeUnit: direction < 0 ? other.text.length : 0 }
          : null;
      }
      const { all, index } = paragraphOf(doc, segmentId, names);
      const front = all[direction < 0 ? index - 1 : index];
      const back = all[direction < 0 ? index : index + 1];
      const last = front?.segments.at(-1);
      const first = back?.segments[0];
      if (!front || !back || !last || !first) return null;
      if (front.speakerId === "mixed") return mergeSegments(doc, [last, first]);
      // 見出しで分かれている同じ話者の段落は、見出しを消すまでつながらない。
      if (front.speakerId === back.speakerId && !first.paragraph) return null;
      const result = await send({
        type: "JoinParagraph",
        baseDocRevision: doc.docRevision,
        segmentIds: back.segments.map((s) => s.id),
        speakerId: front.speakerId,
      });
      if (result.status === "rejected") return null;
      const after = await waitChanged(doc, back.segments.map((s) => s.id));
      if (after && !after.segments.some((s) => s.id === first.id)) {
        // Enter で分けた発話が 1 つに戻った: つなぎ目だった所へ。
        const joined = after.segments[doc.segments.indexOf(last)];
        return joined ? { segmentId: joined.id, codeUnit: last.text.length } : null;
      }
      return direction < 0
        ? { segmentId: first.id, codeUnit: 0 }
        : { segmentId: last.id, codeUnit: last.text.length };
    });
  };

  /** 範囲を選んで Shift+Enter: 選んだ発話を 1 つに結合する。 */
  const mergeSelection = () => {
    if (readOnly) return;
    const points = selectionPoints();
    if (!points) return;
    void withCaret(async () => {
      if (!(await flushDrafts())) return null;
      const doc = docRef.current;
      const span = doc && selectionSpan(doc.segments, points.anchor, points.focus);
      if (!doc || !span) return null;
      const ids = new Set(segmentsInSpan(doc.segments, span));
      if (ids.size < 2) return null;
      return mergeSegments(doc, doc.segments.filter((s) => ids.has(s.id)));
    });
  };

  return { joinAt, mergeSelection };
}
