import type { SegmentView, SpeakerView } from "@desktop-asr/contract";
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

const TICK_STEPS_SEC = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800];

/** 目盛りの間隔（秒）。目盛りどうしが minGap px 以上あくもののうち最小。 */
export function tickStepSeconds(pps: number, minGap = 48): number {
  return TICK_STEPS_SEC.find((step) => step * pps >= minGap) ?? 3600;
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
