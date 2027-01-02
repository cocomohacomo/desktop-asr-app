import {
  comboFromEvent,
  shortcutActionOf,
  type Bindings,
  type BoundaryAction,
} from "./keyboardShortcuts.ts";
import type {
  ChunkEdge,
  SegmentView,
  SpeakerView,
} from "@desktop-asr/contract";
import { loadPref, savePref } from "./localPref.ts";
import { segmentSpeakerKey } from "./paragraphs.ts";
import { tr } from "../i18n.ts";
import { BOUNDARY_FINE_MS, CHUNK_EDGE_MS } from "./limits.ts";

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

/** 時刻の目盛り（`14:05:30`）。`seconds` は 0 時からの秒で、日をまたいだら 0 時から数え直す。 */
export function formatClockTick(seconds: number, step: number): string {
  const day = ((seconds % 86_400) + 86_400) % 86_400;
  const whole = Math.floor(day + 1e-6);
  const two = (n: number) => String(n).padStart(2, "0");
  const base = [Math.floor(whole / 3600) % 24, Math.floor((whole % 3600) / 60), whole % 60].map(two).join(":");
  return step >= 1 ? base : `${base}.${Math.round((day - whole) * 10) % 10}`;
}

/** 発話の区切りの前後は少し重なることがあるので、これより長く重なったときだけ列を分ける（秒）。 */
const LANE_OVERLAP_SEC = 0.1;

/**
 * 同じ時間に話している発話（Web会議の自分と相手など）を、左右 2 列に分ける。1 列に重ねると、下の帯が
 * 隠れて押せない。重ならない発話は入れない（帯の幅いっぱいに出す）。発話は開始順。
 */
export function bandLanes(
  segments: readonly Pick<SegmentView, "id" | "start" | "end">[],
  rate: number,
): Map<string, 0 | 1> {
  const lanes = new Map<string, 0 | 1>();
  const margin = LANE_OVERLAP_SEC * rate;
  /** 列ごとの、いちばん後まで続く発話。 */
  const last: [typeof segments[number] | null, typeof segments[number] | null] = [null, null];
  for (const segment of segments) {
    const busy = (lane: 0 | 1) => last[lane] !== null && last[lane].end - segment.start > margin;
    const lane = busy(0) && !busy(1) ? 1 : 0;
    const other = last[lane === 0 ? 1 : 0];
    if (busy(lane === 0 ? 1 : 0) && other) {
      lanes.set(segment.id, lane);
      if (!lanes.has(other.id)) lanes.set(other.id, lane === 0 ? 1 : 0);
    }
    if (!last[lane] || segment.end >= last[lane].end) last[lane] = segment;
  }
  return lanes;
}

/** 話者の色番号（1〜9。話者メニューの番号と Alt+数字に対応）。10 人目からは 9 色を繰り返す。 */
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

/** 並びごとの、そこまででいちばん遅い終わり。並びは描き直しのたびには変わらないので、1 度だけ求める。 */
const latestEnds = new WeakMap<object, readonly number[]>();

/** `segments[0..=i]` のいちばん遅い終わり。長い発話の中に短い発話があると、終わりは開始順に並ばない。 */
export function latestEndsOf(segments: readonly { end: number }[]): readonly number[] {
  let ends = latestEnds.get(segments);
  if (!ends) {
    let latest = -Infinity;
    ends = segments.map((s) => (latest = Math.max(latest, s.end)));
    latestEnds.set(segments, ends);
  }
  return ends;
}

/**
 * 表示範囲 [from, to]（サンプル）にかかるセグメントの添字範囲 [first, last)。
 * セグメントは開始順に並んでいる前提。長い発話に重なって話していると、範囲の外のものも間に入る。
 */
export function visibleRange(
  segments: readonly Pick<SegmentView, "start" | "end">[],
  from: number,
  to: number,
): [number, number] {
  const ends = latestEndsOf(segments);
  let lo = 0;
  let hi = segments.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (ends[mid]! < from) lo = mid + 1;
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

/** タイムラインの上下の余白（px）。先頭・末尾の帯と、その外側の切り取りのつまみが端に貼りつかないように。 */
export const TIMELINE_PAD = 18;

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

/** 再生中のセグメントを端に置くときの、上（下）の余白（px）。 */
export const FOLLOW_MARGIN = 24;

/** `samples` までに始まったセグメントのうち、最後のものの添字（無ければ -1）。 */
export function startedIndex(segments: readonly Pick<SegmentView, "start">[], samples: number): number {
  let lo = 0;
  let hi = segments.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (segments[mid]!.start <= samples) lo = mid + 1;
    else hi = mid;
  }
  return lo - 1;
}

/**
 * 再生中のタイムラインの scrollTop。セグメントが収まれば中央に、収まらなければ先頭を上端（余白を空けて）に置く。
 * それで再生位置が見えなくなるなら、再生位置を上端に置く。どれも px（トラックの上端から）。
 */
export function followScroll({
  top,
  bottom,
  playhead,
  height,
  max,
}: {
  top: number;
  bottom: number;
  playhead: number;
  height: number;
  max: number;
}): number {
  const margin = Math.min(FOLLOW_MARGIN, height / 4);
  const fits = bottom - top <= height - margin * 2;
  const wanted = fits ? (top + bottom - height) / 2 : top - margin;
  const visible = playhead >= wanted && playhead <= wanted + height - margin;
  return Math.min(max, Math.max(0, visible ? wanted : playhead - margin));
}

/** 本文で選んだセグメントを見せる scrollTop（再生中と同じ規則で、中央か、収まらなければ先頭を上端に）。 */
export function segmentScroll(
  segment: Pick<SegmentView, "start" | "end">,
  rate: number,
  pps: number,
  height: number,
  scrollHeight: number,
): number {
  const top = timelineY(segment.start, rate, pps);
  const bottom = timelineY(segment.end, rate, pps);
  return followScroll({ top, bottom, playhead: top, height, max: Math.max(0, scrollHeight - height) });
}

/**
 * 再生位置 `at` で見せるセグメント（始まりの時刻、無ければ -1）と、その scrollTop。
 * セグメントの後の無音で再生位置が外へ出るなら、先に次のセグメントを見せる（行き過ぎて戻らないように）。
 */
export function followTarget(
  segments: readonly Pick<SegmentView, "start" | "end">[],
  at: number,
  rate: number,
  pps: number,
  height: number,
  scrollHeight: number,
): { key: number; top: number } {
  const playhead = timelineY(at, rate, pps);
  const max = Math.max(0, scrollHeight - height);
  const put = (segment: Pick<SegmentView, "start" | "end"> | undefined) => {
    const top = segment ? timelineY(segment.start, rate, pps) : playhead;
    const bottom = segment ? timelineY(segment.end, rate, pps) : playhead;
    const wanted = followScroll({ top, bottom, playhead, height, max });
    // 再生位置に関係なく置ける所と同じなら、このセグメントを見せたまま再生位置も見える。
    const fits = wanted === followScroll({ top, bottom, playhead: top, height, max });
    return { key: segment?.start ?? -1, top: wanted, fits };
  };
  const index = startedIndex(segments, at);
  const current = put(segments[index]);
  const next = segments[index + 1];
  if (next && !(index >= 0 && (current.fits || at <= segments[index]!.end))) {
    const ahead = put(next);
    if (ahead.fits) return ahead;
  }
  return current;
}

/** 引出線の形（ガターの左端の y1 から右端の y2 へ、直線で）。 */
export function leaderPath(y1: number, y2: number, width: number): string {
  return `M0 ${y1.toFixed(1)}L${width} ${y2.toFixed(1)}`;
}

/**
 * 境界を Shift+↑↓ で動かす量（サンプル）。拡大率の 2px 分（10ms 以上）、押し続けると加速する。
 */
export function timelineBoundaryStep(
  rate: number,
  pps: number,
  repeats: number,
): number {
  const base = Math.max(fineBoundaryStep(rate), Math.round((rate / pps) * 2));
  const factor = repeats < 6 ? 1 : repeats < 16 ? 2 : repeats < 30 ? 4 : 8;
  return base * factor;
}

/**
 * タイムラインで動かせる境界。チャンク境界（最後以外のチャンクの終わり、動かすと前後を再認識）と、
 * 発話境界（同じチャンクで時間順に続く 2 発話のあいだ、W1-3。時刻だけを直し再認識しない）。
 * `at` は今の位置、`min`〜`max` は動かせる範囲（前の始まり〜後の終わり）。
 */
export interface TimelineBoundary {
  key: string;
  kind: "chunk" | "segment";
  /** チャンク境界ならその前のチャンク、発話境界ならその前の発話の ID。 */
  id: string;
  at: number;
  min: number;
  max: number;
}

interface Span {
  id: string;
  start: number;
  end: number;
}

/** 動かした後のチャンクの最短の長さ（秒）。これより短いと認識し直せない。 */
const MIN_CHUNK_SECONDS = 0.5;

/** チャンクの端と、動かせる範囲（両端を含む）。 */
export interface ChunkEdgeRange {
  chunkId: string;
  edge: ChunkEdge;
  at: number;
  limits: readonly [number, number];
}

/**
 * `chunks[index]` の始まり・終わりを動かせる範囲。隣のチャンクと接していれば共通の境界を、離れていれば
 * 隣のチャンクか音声の端まで動かせる。縮む側に、チャンクの最短の長さと発話の時間を残す。
 */
export function chunkEdgeRange(
  chunks: readonly Span[],
  segments: readonly Span[],
  index: number,
  edge: ChunkEdge,
  rate: number,
  total: number,
): ChunkEdgeRange | null {
  const chunk = chunks[index];
  if (!chunk) return null;
  const at = chunk[edge];
  const before = chunks[index - 1];
  const after = chunks[index + 1];
  const left = edge === "end" ? chunk : before?.end === at ? before : undefined;
  const right = edge === "start" ? chunk : after?.start === at ? after : undefined;
  const shortest = Math.round(rate * MIN_CHUNK_SECONDS);
  const inside = (span: Span) => (s: Span) => span.start <= s.start && s.start < span.end;
  const last = left && segments.findLast(inside(left));
  const first = right && segments.find(inside(right));
  const min = left
    ? Math.max(left.start + shortest, last ? last.start + 1 : 0)
    : (before?.end ?? 0);
  const max = right
    ? Math.min(right.end - shortest, first ? first.end - 1 : Infinity)
    : (after?.start ?? Math.max(total, at));
  return { chunkId: chunk.id, edge, at, limits: [Math.min(min, at), Math.max(max, at)] };
}

/** その位置を含むチャンクの番号。無ければ、いちばん近いもの（チャンクが無ければ -1）。 */
export function chunkIndexAt(chunks: readonly Span[], position: number): number {
  let best = -1;
  let distance = Infinity;
  chunks.forEach((chunk, i) => {
    const away = Math.max(chunk.start - position, position - chunk.end + 1, 0);
    if (away < distance) [best, distance] = [i, away];
  });
  return best;
}

/** キーで端を動かす 1 回分（サンプル）。50 ms から、押し続けると速くなる。 */
export function chunkEdgeStep(rate: number, repeats: number): number {
  const factor = repeats < 6 ? 1 : repeats < 16 ? 2 : repeats < 30 ? 4 : 8;
  return Math.round((rate * CHUNK_EDGE_MS) / 1000) * factor;
}

/** 動かせる境界を時刻順に並べる（同じ時刻ならチャンク境界が先）。 */
export function timelineBoundaries(
  chunks: readonly Span[],
  segments: readonly (Span & { timePrecision?: string })[],
): TimelineBoundary[] {
  const result: TimelineBoundary[] = [];
  chunks.slice(0, -1).forEach((chunk, i) => {
    const next = chunks[i + 1]!;
    result.push({
      key: `chunk:${chunk.id}`,
      kind: "chunk",
      id: chunk.id,
      at: chunk.end,
      min: chunk.start,
      // 離れたチャンクなら、終わりだけを次の始まりまで動かせる。
      max: chunk.end === next.start ? next.end : next.start,
    });
  });
  // チャンクは時刻順で重ならないので二分探索する。先頭から探すと、発話数×チャンク数の時間がかかる。
  const chunkAt = (position: number) => {
    let lo = 0;
    let hi = chunks.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (chunks[mid]!.end <= position) lo = mid + 1;
      else hi = mid;
    }
    const chunk = chunks[lo];
    return chunk && chunk.start <= position ? chunk : undefined;
  };
  segments.slice(0, -1).forEach((segment, i) => {
    const next = segments[i + 1]!;
    if (segment.timePrecision === "chunk" || next.timePrecision === "chunk") return;
    if (segment.start >= next.start || segment.end > next.start) return;
    const chunk = chunkAt(segment.start);
    if (!chunk || chunk !== chunkAt(next.start)) return;
    result.push({
      key: `segment:${segment.id}`,
      kind: "segment",
      id: segment.id,
      at: segment.end,
      min: segment.start,
      max: Math.min(next.end, chunk.end),
    });
  });
  return result.sort((a, b) => a.at - b.at || (a.kind === b.kind ? 0 : a.kind === "chunk" ? -1 : 1));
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
  return tr("timelineView.formatDelta", { value: seconds >= 0 ? "+" : "−", abs: Math.abs(seconds).toFixed(3) });
}

/**
 * Tab（Shift+←→ ならチャンク境界だけ）で移る境界のキー（時刻順, §16.20.2）。
 * 今の境界が無ければ、`position`（再生位置）より後（→）・前（←）の最も近い境界。
 * `kind` を指定したら、その種類の境界だけを順にたどる（今の境界が別の種類でも、その時刻から探す）。
 */
export function adjacentBoundary(
  all: readonly TimelineBoundary[],
  currentKey: string | null,
  position: number,
  direction: "prev" | "next",
  kind?: TimelineBoundary["kind"],
): string | null {
  const current = currentKey == null ? undefined : all.find((b) => b.key === currentKey);
  const boundaries = kind ? all.filter((b) => b.kind === kind) : all;
  if (boundaries.length === 0) return null;
  if (current && kind && current.kind !== kind) {
    // 別の種類の境界から: その時刻より後・前の最も近い、指定の種類の境界。
    return adjacentBoundary(boundaries, null, current.at, direction);
  }
  const at =
    currentKey == null ? -1 : boundaries.findIndex((b) => b.key === currentKey);
  if (at >= 0) {
    const to = at + (direction === "next" ? 1 : -1);
    return boundaries[Math.max(0, Math.min(boundaries.length - 1, to))]!.key;
  }
  if (direction === "next") {
    return (boundaries.find((b) => b.at > position) ?? boundaries.at(-1))!.key;
  }
  return ([...boundaries].reverse().find((b) => b.at < position) ?? boundaries[0])!.key;
}

/** 境界にフォーカスがあるときのキー操作（タイムラインの縦の向きに合わせる）。 */
export type BoundaryKeyAction =
  | { type: "move"; direction: -1 | 1; fine: boolean }
  | { type: "go"; direction: "prev" | "next"; chunkOnly: boolean }
  | { type: "commit" }
  | { type: "cancel" };

const BOUNDARY_ACTIONS: Record<BoundaryAction, BoundaryKeyAction> = {
  boundaryEarlier: { type: "move", direction: -1, fine: false },
  boundaryLater: { type: "move", direction: 1, fine: false },
  boundaryEarlierFine: { type: "move", direction: -1, fine: true },
  boundaryLaterFine: { type: "move", direction: 1, fine: true },
  boundaryPrev: { type: "go", direction: "prev", chunkOnly: false },
  boundaryNext: { type: "go", direction: "next", chunkOnly: false },
  boundaryPrevChunk: { type: "go", direction: "prev", chunkOnly: true },
  boundaryNextChunk: { type: "go", direction: "next", chunkOnly: true },
  boundaryCommit: { type: "commit" },
};

/** 境界を選んでいるときに割り当てたキー。Esc は取消（動かしていなければ本文へ戻る）で固定。 */
export function boundaryKeyAction(
  event: Parameters<typeof comboFromEvent>[0],
  bindings: Bindings,
): BoundaryKeyAction | null {
  const combo = comboFromEvent(event);
  if (combo === "Escape") return { type: "cancel" };
  const action = shortcutActionOf(combo, bindings, ["boundary"]);
  return action in BOUNDARY_ACTIONS ? BOUNDARY_ACTIONS[action as BoundaryAction] : null;
}

/** 細かく動かすときの 1 回分（10 ms）。 */
export function fineBoundaryStep(rate: number): number {
  return Math.max(1, Math.round((rate * BOUNDARY_FINE_MS) / 1000));
}
