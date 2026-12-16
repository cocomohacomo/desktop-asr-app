import type { ChunkView, SegmentView } from "@desktop-asr/contract";

/** チャンクごとの発話（発話の `chunkIds` から。文書の順）。 */
export function segmentsByChunk(
  segments: readonly SegmentView[],
): Map<string, SegmentView[]> {
  const map = new Map<string, SegmentView[]>();
  for (const segment of segments) {
    for (const chunkId of segment.chunkIds) {
      const list = map.get(chunkId);
      if (list) list.push(segment);
      else map.set(chunkId, [segment]);
    }
  }
  return map;
}

export interface ChunkProgress {
  total: number;
  recognized: number;
  recognizing: number;
  unrecognized: number;
  error: number;
  /** 認識済みの割合（0〜1。チャンクが無ければ 0）。 */
  ratio: number;
}

/** チャンクの認識の進み。 */
export function chunkProgress(chunks: readonly ChunkView[]): ChunkProgress {
  const count = { recognized: 0, recognizing: 0, unrecognized: 0, error: 0 };
  for (const chunk of chunks) count[chunk.state] += 1;
  return {
    total: chunks.length,
    ...count,
    ratio: chunks.length === 0 ? 0 : count.recognized / chunks.length,
  };
}

/**
 * 今動いているチャンク（録音中は最後のチャンク、それ以外は最初の認識中のチャンク）。
 * 無ければ `null`。
 */
export function liveChunkId(
  chunks: readonly ChunkView[],
  recording: boolean,
): string | null {
  if (recording) return chunks.at(-1)?.id ?? null;
  return chunks.find((c) => c.state === "recognizing")?.id ?? null;
}

/** 一覧に出す本文の抜粋（空白をまとめ、長ければ末尾を…にする）。 */
export function excerpt(text: string, max = 40): string {
  const flat = text.replace(/\s+/g, " ").trim();
  return flat.length > max ? `${flat.slice(0, max - 1)}…` : flat;
}

/** 認識途中の本文の末尾（流れて見えるよう、長ければ先頭を…にする）。 */
export function partialTail(text: string, max = 60): string {
  const flat = text.replace(/\s+/g, " ").trim();
  return flat.length > max ? `…${flat.slice(flat.length - (max - 1))}` : flat;
}
