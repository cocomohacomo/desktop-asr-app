import type { DocumentView, SegmentView } from "@desktop-asr/contract";
import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type RefObject,
} from "react";
import {
  bandColor,
  leaderPath,
  pxPerSecond,
  samplesAtY,
  segmentAtTime,
  speakerColorIndex,
  TIMELINE_PAD,
  timelineScrollFor,
  timelineY,
} from "../app/timelineView.ts";
import styles from "./LeaderLines.module.css";

export interface LeaderLinesProps {
  document: DocumentView | null;
  zoom: number;
  /** タイムラインのスクロール要素。 */
  timelineRef: RefObject<HTMLDivElement | null>;
  activeSegmentId: string | null;
  selectedSegments: ReadonlySet<string>;
}

/** ガターの幅（px）。 */
const WIDTH = 28;
/** 帯の右端からガターまで（タイムラインの中に引く長さ、px）。 */
const STUB = 14;
/** 一度に引く線の上限（本文に見えている発話がこれより多いときは先頭から）。 */
const MAX_LINES = 240;

interface Line {
  id: string;
  d: string;
  color: string;
  strong: boolean;
  /** 帯がタイムラインの表示範囲の外（端に寄せて薄く引く）。 */
  outside: boolean;
}

interface Box {
  top: number;
  bottom: number;
  /** 1 行目の中央。 */
  firstLine: number;
}

function segmentBox(id: string): Box | null {
  const el = window.document.getElementById(`segment-${id}`);
  if (!el) return null;
  const rects = el.getClientRects();
  if (rects.length === 0) {
    const r = el.getBoundingClientRect();
    return { top: r.top, bottom: r.bottom, firstLine: (r.top + r.bottom) / 2 };
  }
  const first = rects[0]!;
  return {
    top: first.top,
    bottom: rects[rects.length - 1]!.bottom,
    firstLine: first.top + first.height / 2,
  };
}

/** 画面上の y より下に掛かる最初の発話（下端が y より下）。 */
function firstSegmentBelow(
  segments: readonly SegmentView[],
  y: number,
): number {
  let lo = 0;
  let hi = segments.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    const box = segmentBox(segments[mid]!.id);
    if (box && box.bottom <= y) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** タイムラインの基準の高さ（表示範囲の上端から）。両端の余白の分だけ内側。 */
function timelineAnchor(tl: HTMLElement, ratio: number): number {
  return TIMELINE_PAD + ratio * (tl.clientHeight - 2 * TIMELINE_PAD);
}

function transcriptBody(gutter: HTMLElement | null): HTMLElement | null {
  return (
    gutter?.parentElement?.querySelector<HTMLElement>("[data-transcript-body]") ??
    null
  );
}

/**
 * タイムラインと本文のあいだのガター（APP-01 v3.0 段階 5）。
 * - 各帯から本文の発話の 1 行目へ引出線を引く。キャレットのある発話・選択中は濃く。
 * - 本文とタイムラインのスクロールを連動させる。本文の基準の高さ（スクロールの進み具合に応じて上端〜下端）
 *   にある時刻を、タイムラインの同じ割合の高さに置く。タイムラインを直接スクロールしたときは逆向きに合わせる。
 */
export function LeaderLines({
  document,
  zoom,
  timelineRef,
  activeSegmentId,
  selectedSegments,
}: LeaderLinesProps) {
  const gutterRef = useRef<HTMLDivElement>(null);
  const [lines, setLines] = useState<Line[]>([]);
  const [size, setSize] = useState(0);
  const segments = useMemo(() => document?.segments ?? [], [document]);
  const rate = document?.audio?.sampleRate ?? 16_000;
  const pps = pxPerSecond(zoom);
  const colors = useMemo(
    () => speakerColorIndex(document?.speakers ?? []),
    [document?.speakers],
  );

  const state = useRef({
    segments,
    rate,
    pps,
    colors,
    activeSegmentId,
    selectedSegments,
  });
  state.current = { segments, rate, pps, colors, activeSegmentId, selectedSegments };
  /** こちらで動かしたスクロール位置（その scroll イベントは連動させない）。 */
  const expected = useRef(new Map<HTMLElement, number>());
  const frame = useRef(0);

  const api = useMemo(() => {
    const setScroll = (el: HTMLElement, top: number) => {
      el.scrollTop = top;
      expected.current.set(el, el.scrollTop);
    };

    /** スクロールの進み具合（0〜1）。基準の高さを上端から下端へ移し、両端で端どうしがそろうようにする。 */
    const progress = (el: HTMLElement) => {
      const max = el.scrollHeight - el.clientHeight;
      return max > 0 ? Math.min(1, Math.max(0, el.scrollTop / max)) : 0;
    };

    /** 本文の基準の高さにある時刻を、タイムラインの同じ割合の高さに置く。 */
    const syncFromText = () => {
      const { segments, rate, pps } = state.current;
      const tl = timelineRef.current;
      const body = transcriptBody(gutterRef.current);
      if (!tl || !body || segments.length === 0) return;
      const ratio = progress(body);
      const b = body.getBoundingClientRect();
      const anchor = b.top + body.clientHeight * ratio;
      const index = firstSegmentBelow(segments, anchor);
      const segment = segments[Math.min(index, segments.length - 1)]!;
      const box = segmentBox(segment.id);
      if (!box) return;
      const fraction =
        index >= segments.length
          ? 1
          : Math.min(1, Math.max(0, (anchor - box.top) / Math.max(1, box.bottom - box.top)));
      setScroll(
        tl,
        timelineScrollFor(segment, fraction, timelineAnchor(tl, ratio), rate, pps),
      );
    };

    /** タイムラインの基準の高さにある時刻へ本文を動かす。 */
    const syncFromTimeline = () => {
      const { segments, rate, pps } = state.current;
      const tl = timelineRef.current;
      const body = transcriptBody(gutterRef.current);
      if (!tl || !body) return;
      const ratio = progress(tl);
      const y = tl.scrollTop + timelineAnchor(tl, ratio);
      const hit = segmentAtTime(segments, samplesAtY(y, rate, pps));
      if (!hit) return;
      const box = segmentBox(segments[hit.index]!.id);
      if (!box) return;
      const anchor = body.getBoundingClientRect().top + body.clientHeight * ratio;
      const target = box.top + (box.bottom - box.top) * hit.fraction;
      setScroll(body, body.scrollTop + (target - anchor));
    };

    const draw = () => {
      frame.current = 0;
      const { segments, rate, pps, colors, activeSegmentId, selectedSegments } =
        state.current;
      const gutter = gutterRef.current;
      const tl = timelineRef.current;
      const body = transcriptBody(gutter);
      if (!gutter || !tl || !body) return;
      const g = gutter.getBoundingClientRect();
      const b = body.getBoundingClientRect();
      const t = tl.getBoundingClientRect();
      const next: Line[] = [];
      for (
        let i = firstSegmentBelow(segments, b.top);
        i < segments.length && next.length < MAX_LINES;
        i += 1
      ) {
        const segment = segments[i]!;
        const box = segmentBox(segment.id);
        if (!box) continue;
        if (box.top > b.bottom) break;
        if (box.firstLine < b.top) continue;
        const bandTop = t.top - tl.scrollTop + timelineY(segment.start, rate, pps);
        const bandBottom = t.top - tl.scrollTop + timelineY(segment.end, rate, pps);
        const bandY = bandTop + Math.min(4, (bandBottom - bandTop) / 2);
        const clamped = Math.min(t.bottom - 1, Math.max(t.top + 1, bandY));
        next.push({
          id: segment.id,
          d: `M${-STUB} ${(clamped - g.top).toFixed(1)}H0${leaderPath(clamped - g.top, box.firstLine - g.top, WIDTH)}`,
          color: bandColor(segment, colors),
          strong:
            segment.id === activeSegmentId || selectedSegments.has(segment.id),
          outside: clamped !== bandY,
        });
      }
      setSize(g.height);
      setLines(next);
    };
    const schedule = () => {
      if (!frame.current) frame.current = requestAnimationFrame(draw);
    };

    /** こちらが動かした位置の scroll イベントなら true（一度だけ）。 */
    const isEcho = (el: HTMLElement) => {
      const value = expected.current.get(el);
      if (value === undefined) return false;
      expected.current.delete(el);
      return Math.abs(el.scrollTop - value) <= 1.5;
    };

    return { syncFromText, syncFromTimeline, schedule, isEcho };
  }, [timelineRef]);

  // スクロール・大きさの変化で連動し、線を引き直す。
  useEffect(() => {
    const tl = timelineRef.current;
    const gutter = gutterRef.current;
    const body = transcriptBody(gutter);
    if (!tl || !body || !gutter) return;
    const onText = () => {
      if (!api.isEcho(body)) api.syncFromText();
      api.schedule();
    };
    const onLine = () => {
      if (!api.isEcho(tl)) api.syncFromTimeline();
      api.schedule();
    };
    body.addEventListener("scroll", onText, { passive: true });
    tl.addEventListener("scroll", onLine, { passive: true });
    const resize = new ResizeObserver(() => {
      api.syncFromText();
      api.schedule();
    });
    resize.observe(body);
    resize.observe(tl);
    // 本文の中身の折り返し（行間の変更・入力・フォントの読み込み）でも引き直す。枠の大きさは変わらないため。
    const reflow = new ResizeObserver(() => api.schedule());
    const observeContent = () => {
      reflow.disconnect();
      for (const child of Array.from(body.children)) reflow.observe(child);
    };
    observeContent();
    const mutation = new MutationObserver((records) => {
      if (records.some((r) => r.type === "childList" && r.target === body)) {
        observeContent();
      }
      api.schedule();
    });
    mutation.observe(body, {
      subtree: true,
      childList: true,
      characterData: true,
      attributes: true,
      attributeFilter: ["style", "class"],
    });
    const fonts = window.document.fonts;
    const onFonts = () => api.schedule();
    fonts?.addEventListener?.("loadingdone", onFonts);
    return () => {
      body.removeEventListener("scroll", onText);
      tl.removeEventListener("scroll", onLine);
      resize.disconnect();
      reflow.disconnect();
      mutation.disconnect();
      fonts?.removeEventListener?.("loadingdone", onFonts);
      if (frame.current) cancelAnimationFrame(frame.current);
      frame.current = 0;
    };
  }, [api, timelineRef, document === null]);

  // 拡大率・本文が変わったら本文を基準に合わせ直す（タイムライン側の拡大の基準位置より優先）。
  useLayoutEffect(() => {
    api.syncFromText();
    api.schedule();
  }, [api, pps, segments]);

  // キャレット・選択の変化は線の濃さだけ。
  useEffect(() => {
    api.schedule();
  }, [api, activeSegmentId, selectedSegments]);

  return (
    <div ref={gutterRef} className={styles.gutter} aria-hidden="true">
      <svg width={WIDTH} height={size} className={styles.svg}>
        {lines.map((line) => (
          <path
            key={line.id}
            d={line.d}
            stroke={line.color}
            className={[
              styles.line,
              line.strong ? styles.strong : "",
              line.outside ? styles.outside : "",
            ]
              .filter(Boolean)
              .join(" ")}
          />
        ))}
      </svg>
    </div>
  );
}
