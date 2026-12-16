/** 再認識の範囲の前後（モックの再認識と、ロック中の表示が使う）。 */
export type ContextPreview =
  | { kind: "null" }
  | { kind: "audio"; start: number; end: number };

export interface RecognitionPreview {
  before: ContextPreview;
  target: { start: number; end: number };
  after: ContextPreview;
}

/**
 * 再認識の前・指定・後（16.2）。
 * 音声の先頭・末尾に接する側は Null で埋める。
 */
export function recognitionWindowPreview(
  from: number,
  to: number,
  total: number,
  edges: readonly number[],
): RecognitionPreview | null {
  const start = Math.min(from, to);
  const end = Math.max(from, to);
  if (total <= 0 || end <= start || start < 0 || end > total) return null;
  const marks = [0, total, ...edges].filter(
    (edge) => edge >= 0 && edge <= total,
  );
  const beforeStart = marks.reduce(
    (best, edge) => (edge < start ? Math.max(best, edge) : best),
    0,
  );
  const afterEnd = marks.reduce(
    (best, edge) => (edge > end ? Math.min(best, edge) : best),
    total,
  );
  return {
    before:
      start <= 0 || beforeStart >= start
        ? { kind: "null" }
        : { kind: "audio", start: beforeStart, end: start },
    target: { start, end },
    after:
      end >= total || afterEnd <= end
        ? { kind: "null" }
        : { kind: "audio", start: end, end: afterEnd },
  };
}
