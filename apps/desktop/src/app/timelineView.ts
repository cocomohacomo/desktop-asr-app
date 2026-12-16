import type {
  RecognitionLock,
  SegmentView,
  SpeakerView,
} from "@desktop-asr/contract";
import { loadPref, savePref } from "./localPref.ts";
import { segmentSpeakerKey } from "./paragraphs.ts";

/**
 * 縦タイムライン（v3.0, 波形ビューの代わり）の計算。
 * 縦軸が時間。拡大率は 1 秒あたりの px。
 */
export const TIMELINE_ZOOM_PX_PER_SEC = [1, 2, 4, 8, 16, 32, 64, 128] as const;
export const TIMELINE_DEFAULT_ZOOM = 2;
const ZOOM_KEY = "desktop-asr.timelineZoom";

export function clampZoom(index: number): number {
  if (!Number.isFinite(index)) return TIMELINE_DEFAULT_ZOOM;
  return Math.max(
    0,
    Math.min(TIMELINE_ZOOM_PX_PER_SEC.length - 1, Math.round(index)),
  );
}

export function loadTimelineZoom(
  storage?: Pick<Storage, "getItem"> | null,
): number {
  const raw = loadPref(ZOOM_KEY, storage);
  return raw === null ? TIMELINE_DEFAULT_ZOOM : clampZoom(Number(raw));
}

export function saveTimelineZoom(
  index: number,
  storage?: Pick<Storage, "setItem"> | null,
) {
  savePref(ZOOM_KEY, String(clampZoom(index)), storage);
}

export function pxPerSecond(zoom: number): number {
  return TIMELINE_ZOOM_PX_PER_SEC[clampZoom(zoom)]!;
}

const TICK_STEPS_SEC = [
  0.1, 0.2, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600,
];

/** 目盛りの間隔（秒）。目盛りどうしが minGap px 以上あくもののうち最小。 */
export function tickStepSeconds(pps: number, minGap = 48): number {
  return TICK_STEPS_SEC.find((step) => step * pps >= minGap) ?? 3600;
}

/**
 * 細かい目盛り（数字なし）の間隔（秒）。主目盛りを割り切れて、minGap px 以上あくもののうち最小。
 * 拡大するほど細かくなる（例: 128px/秒なら 0.5 秒ごとの数字に 0.1 秒の目盛り）。無ければ null。
 */
export function minorTickStepSeconds(pps: number, minGap = 8): number | null {
  const major = tickStepSeconds(pps);
  const divides = (step: number) => {
    const n = major / step;
    return Math.abs(n - Math.round(n)) < 1e-6 && Math.round(n) > 1;
  };
  return TICK_STEPS_SEC.find((step) => step < major && step * pps >= minGap && divides(step)) ?? null;
}

/** 目盛りの数字。1 秒より細かい間隔では小数 1 桁まで出す（`00:12.5`）。 */
export function formatTick(seconds: number, step: number): string {
  const whole = Math.floor(seconds + 1e-6);
  const h = Math.floor(whole / 3600);
  const m = Math.floor((whole % 3600) / 60);
  const s = whole % 60;
  const two = (n: number) => String(n).padStart(2, "0");
  const base = h > 0 ? `${h}:${two(m)}:${two(s)}` : `${two(m)}:${two(s)}`;
  if (step >= 1) return base;
  const tenth = Math.round((seconds - whole) * 10) % 10;
  return `${base}.${tenth}`;
}

/** 話者の色番号（1〜9。凡例の番号と Alt+数字に対応）。10 人目からは 9 色を繰り返す。 */
export function speakerColorIndex(
  speakers: readonly Pick<SpeakerView, "id">[],
): Map<string, number> {
  return new Map(speakers.map((s, i) => [s.id, (i % 9) + 1] as const));
}

/** セグメントの帯の色（CSS 変数）。未割当は灰、複数話者は先頭の話者。 */
export function bandColor(
  segment: Pick<SegmentView, "speakerSpans">,
  colors: ReadonlyMap<string, number>,
): string {
  const key = segmentSpeakerKey(segment);
  const id =
    key === "mixed"
      ? (segment.speakerSpans.find((s) => s.speakerId)?.speakerId ?? null)
      : key;
  const index = id ? colors.get(id) : undefined;
  return index ? `var(--speaker-${index})` : "var(--speaker-none)";
}

/**
 * 表示範囲 [from, to]（サンプル）にかかるセグメントの添字範囲 [first, last)。
 * セグメントは開始順に並んでいる前提（終わりも単調とみなす）。
 */
export function visibleRange(
  segments: readonly Pick<SegmentView, "start" | "end">[],
  from: number,
  to: number,
): [number, number] {
  let lo = 0;
  let hi = segments.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (segments[mid]!.end < from) lo = mid + 1;
    else hi = mid;
  }
  let last = lo;
  while (last < segments.length && segments[last]!.start <= to) last += 1;
  return [lo, last];
}

/** 拡大率を変えたとき、基準の位置（画面上の y）にある時刻が動かないスクロール量。 */
export function anchoredScroll(
  scrollTop: number,
  anchorY: number,
  fromPps: number,
  toPps: number,
): number {
  const seconds = (scrollTop + anchorY) / fromPps;
  return Math.max(0, seconds * toPps - anchorY);
}

/** タイムラインの上下の余白（px）。先頭・末尾の帯が端に貼りつかないように。 */
export const TIMELINE_PAD = 12;

/** その時刻（サンプル）のタイムライン上の y（px、トラックの上端から）。 */
export function timelineY(samples: number, rate: number, pps: number): number {
  return TIMELINE_PAD + (samples / rate) * pps;
}

/** タイムライン上の y（px）の時刻（サンプル、0 以上）。 */
export function samplesAtY(y: number, rate: number, pps: number): number {
  return Math.max(0, ((y - TIMELINE_PAD) / pps) * rate);
}

/**
 * その時刻を含むセグメント、無ければ次に始まるセグメントの添字と、その中での位置（0〜1）。
 * 最後のセグメントより後なら最後のセグメントの末尾。セグメントが無ければ null。
 */
export function segmentAtTime(
  segments: readonly Pick<SegmentView, "start" | "end">[],
  samples: number,
): { index: number; fraction: number } | null {
  if (segments.length === 0) return null;
  const [index] = visibleRange(segments, samples, samples);
  if (index >= segments.length) return { index: segments.length - 1, fraction: 1 };
  const segment = segments[index]!;
  const span = segment.end - segment.start;
  const fraction =
    span > 0 ? Math.min(1, Math.max(0, (samples - segment.start) / span)) : 0;
  return { index, fraction };
}

/** 本文のスクロールに合わせるタイムラインの scrollTop。基準の高さ（ビューポート上端から）に時刻を置く。 */
export function timelineScrollFor(
  segment: Pick<SegmentView, "start" | "end">,
  fraction: number,
  anchorOffset: number,
  rate: number,
  pps: number,
): number {
  const samples = segment.start + (segment.end - segment.start) * fraction;
  return Math.max(0, timelineY(samples, rate, pps) - anchorOffset);
}

/** 引出線の形（ガターの左端の y1 から右端の y2 へ、なめらかに）。 */
export function leaderPath(y1: number, y2: number, width: number): string {
  const mid = width / 2;
  return `M0 ${y1.toFixed(1)}C${mid} ${y1.toFixed(1)} ${mid} ${y2.toFixed(1)} ${width} ${y2.toFixed(1)}`;
}

/**
 * 境界を Shift+↑↓ で動かす量（サンプル）。拡大率の 2px 分（10ms 以上）、押し続けると加速する。
 */
export function timelineBoundaryStep(
  rate: number,
  pps: number,
  repeats: number,
): number {
  const base = Math.max(Math.round(rate * 0.01), Math.round((rate / pps) * 2));
  const factor = repeats < 6 ? 1 : repeats < 16 ? 2 : repeats < 30 ? 4 : 8;
  return base * factor;
}

/** その位置にいちばん近い境界（最後以外のチャンクの終わり）。Alt+B で移る先。 */
export function nearestBoundary(
  chunks: readonly { id: string; end: number }[],
  position: number,
): string | null {
  let best: { id: string; distance: number } | null = null;
  for (const chunk of chunks.slice(0, -1)) {
    const distance = Math.abs(chunk.end - position);
    if (!best || distance < best.distance) best = { id: chunk.id, distance };
  }
  return best?.id ?? null;
}

/** 境界の前後のチャンクに再認識中の区間が掛かる（境界を動かせない, §16.23.5）。 */
export function boundaryLockedBy(
  chunks: readonly { id: string; start: number; end: number }[],
  chunkId: string,
  locks: readonly RecognitionLock[],
): boolean {
  const index = chunks.findIndex((c) => c.id === chunkId);
  const chunk = chunks[index];
  const next = chunks[index + 1];
  if (!chunk || !next) return true;
  return locks.some((lock) => {
    const { before, target, after } = lock.window;
    return [target, before, after].some(
      (w) => "start" in w && w.start < next.end && w.end > chunk.start,
    );
  });
}

/** 時刻の表示（mm:ss.mmm）。 */
export function formatPrecise(samples: number, rate: number): string {
  const ms = Math.max(0, Math.round((samples / rate) * 1000));
  const m = Math.floor(ms / 60_000);
  const s = Math.floor((ms % 60_000) / 1000);
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}.${String(ms % 1000).padStart(3, "0")}`;
}

/** 動かした量の表示（+0.120 秒）。 */
export function formatDelta(samples: number, rate: number): string {
  const seconds = samples / rate;
  return `${seconds >= 0 ? "+" : "−"}${Math.abs(seconds).toFixed(3)}秒`;
}

/**
 * 仮境界の次の位置。隣のチャンクの中に収める（両端から `margin` 以上離す）。
 * 動かせる境界（最後のチャンク以外の終わり）でなければ `null`。
 */
export function nudgeBoundary(
  chunks: readonly { id: string; start: number; end: number }[],
  chunkId: string,
  current: number,
  delta: number,
  margin: number,
): number | null {
  const index = chunks.findIndex((c) => c.id === chunkId);
  const chunk = chunks[index];
  const next = chunks[index + 1];
  if (!chunk || !next) return null;
  const min = chunk.start + margin;
  const max = next.end - margin;
  if (max <= min) return current;
  return Math.min(max, Math.max(min, Math.round(current + delta)));
}

/**
 * Shift+←→ で移る境界（チャンク単位, §16.20.2）。境界は最後以外のチャンクの終わり。
 * 今の境界が無ければ、`position`（再生位置）より後（→）・前（←）の最も近い境界。
 */
export function adjacentBoundary(
  chunks: readonly { id: string; end: number }[],
  currentChunkId: string | null,
  position: number,
  direction: "prev" | "next",
): string | null {
  const boundaries = chunks.slice(0, -1);
  if (boundaries.length === 0) return null;
  const at =
    currentChunkId == null
      ? -1
      : boundaries.findIndex((c) => c.id === currentChunkId);
  if (at >= 0) {
    const to = at + (direction === "next" ? 1 : -1);
    return boundaries[Math.max(0, Math.min(boundaries.length - 1, to))]!.id;
  }
  if (direction === "next") {
    return (boundaries.find((c) => c.end > position) ?? boundaries.at(-1))!.id;
  }
  return ([...boundaries].reverse().find((c) => c.end < position) ??
    boundaries[0])!.id;
}
