import type { DocumentPatch, DocumentView } from "./generated/index.ts";

/**
 * `DocumentPatch` を手元の文書へ適用する。
 *
 * 版が連続していない（`baseRevision` が手元の版と違う）か、差分の前提と手元の状態が
 * 一致しない場合は `null` を返す。そのときは `GetDocumentSnapshot` で再同期する。
 * コアの参照実装は `crates/app-core/src/projection.rs` の `apply_patch`。
 */
export function applyPatch(
  view: DocumentView,
  patch: DocumentPatch,
): DocumentView | null {
  if (view.docRevision !== patch.baseRevision) return null;
  const segments = [...view.segments];
  for (const block of patch.segmentBlocks) {
    let start = 0;
    if (block.afterId !== null) {
      const anchor = segments.findIndex((s) => s.id === block.afterId);
      if (anchor < 0) return null;
      start = anchor + 1;
    }
    const end = start + block.removeIds.length;
    if (end > segments.length) return null;
    for (let k = 0; k < block.removeIds.length; k++) {
      if (segments[start + k]?.id !== block.removeIds[k]) return null;
    }
    segments.splice(start, block.removeIds.length, ...block.insert);
  }
  let chunks = view.chunks;
  if (patch.chunkBlock) {
    const { at, remove, insert } = patch.chunkBlock;
    if (at + remove > chunks.length) return null;
    chunks = [...chunks.slice(0, at), ...insert, ...chunks.slice(at + remove)];
  }
  return {
    ...view,
    docRevision: patch.docRevision,
    segments,
    chunks,
    speakers: patch.speakers ?? view.speakers,
  };
}
