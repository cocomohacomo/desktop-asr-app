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
  speakerColorIndex,
  timelineY,
} from "../app/timelineView.ts";
import { flushSync } from "react-dom";
import { TIMELINE_SCROLLED_EVENT } from "./Timeline.tsx";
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

function transcriptBody(gutter: HTMLElement | null): HTMLElement | null {
  return (
    gutter?.parentElement?.querySelector<HTMLElement>("[data-transcript-body]") ??
    null
  );
}

/**
 * タイムラインと本文のあいだのガター（APP-01 v3.0 段階 5）。
 * - 各帯から本文の発話の 1 行目へ引出線を引く。キャレットのある発話・選択中は濃く。
 * - 本文とタイムラインのスクロールを連動させる。本文の表示範囲の中央にある発話の引出線が水平になるように
 *   タイムラインを動かす（発話のあいだは割合で補う）。タイムラインを直接スクロールしたときは逆向きに合わせる。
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
      const before = el.scrollTop;
      el.scrollTop = top;
      expected.current.set(el, el.scrollTop);
      if (el === timelineRef.current && el.scrollTop !== before) {
        el.dispatchEvent(new Event(TIMELINE_SCROLLED_EVENT));
      }
    };

    /** 本文・タイムラインを合わせる基準の高さ（画面上の y）。本文の表示範囲の中央。 */
    const centerY = (body: HTMLElement) =>
      body.getBoundingClientRect().top + body.clientTop + body.clientHeight / 2;

    /** 帯の引出線の起点（タイムラインの中身の上端からの y）。 */
    const bandY = (segment: SegmentView, rate: number, pps: number) => {
      const top = timelineY(segment.start, rate, pps);
      const bottom = timelineY(segment.end, rate, pps);
      return top + Math.min(4, (bottom - top) / 2);
    };

    /** 中央の前後の 2 発話（1 行目の中央どうし）と、そのあいだの割合。 */
    const textBracket = (segments: readonly SegmentView[], y: number) => {
      let lo = 0;
      let hi = segments.length;
      while (lo < hi) {
        const mid = (lo + hi) >> 1;
        const box = segmentBox(segments[mid]!.id);
        if (box && box.firstLine <= y) lo = mid + 1;
        else hi = mid;
      }
      const i = Math.max(0, lo - 1);
      const j = Math.min(segments.length - 1, i + 1);
      const a = segmentBox(segments[i]!.id);
      const b = segmentBox(segments[j]!.id);
      if (!a || !b) return null;
      const t =
        j === i || b.firstLine <= a.firstLine
          ? 0
          : Math.min(1, Math.max(0, (y - a.firstLine) / (b.firstLine - a.firstLine)));
      return { i, j, t, a: a.firstLine, b: b.firstLine };
    };

    /**
     * 本文の中央にある発話の引出線が水平になるようにタイムラインを動かす。
     * 中央が 2 つの発話の 1 行目のあいだにあるときは、帯の位置を割合で補って滑らかにつなぐ。
     */
    const syncFromText = () => {
      const { segments, rate, pps } = state.current;
      const tl = timelineRef.current;
      const body = transcriptBody(gutterRef.current);
      if (!tl || !body || segments.length === 0) return;
      const anchor = centerY(body);
      const hit = textBracket(segments, anchor);
      if (!hit) return;
      const ya = bandY(segments[hit.i]!, rate, pps);
      const yb = bandY(segments[hit.j]!, rate, pps);
      // 前の発話より上（先頭の発話の 1 行目が中央より下）なら、その差だけずらす。
      const before = hit.i === 0 && anchor < hit.a ? anchor - hit.a : 0;
      const target = ya + (yb - ya) * hit.t + before;
      const t = tl.getBoundingClientRect();
      setScroll(tl, target - (anchor - t.top - tl.clientTop));
    };

    /** タイムラインの中央の高さにある帯の発話の 1 行目を本文の中央へ動かす（syncFromText の逆）。 */
    const syncFromTimeline = () => {
      const { segments, rate, pps } = state.current;
      const tl = timelineRef.current;
      const body = transcriptBody(gutterRef.current);
      if (!tl || !body || segments.length === 0) return;
      const anchor = centerY(body);
      const t = tl.getBoundingClientRect();
      const y = tl.scrollTop + (anchor - t.top - tl.clientTop);
      let lo = 0;
      let hi = segments.length;
      while (lo < hi) {
        const mid = (lo + hi) >> 1;
        if (bandY(segments[mid]!, rate, pps) <= y) lo = mid + 1;
        else hi = mid;
      }
      const i = Math.max(0, lo - 1);
      const j = Math.min(segments.length - 1, i + 1);
      const ya = bandY(segments[i]!, rate, pps);
      const yb = bandY(segments[j]!, rate, pps);
      const a = segmentBox(segments[i]!.id);
      const b = segmentBox(segments[j]!.id);
      if (!a || !b) return;
      const ratio = j === i || yb <= ya ? 0 : Math.min(1, Math.max(0, (y - ya) / (yb - ya)));
      const before = i === 0 && y < ya ? y - ya : 0;
      const target = a.firstLine + (b.firstLine - a.firstLine) * ratio + before;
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
      // スクロールの通知の中から呼ぶので、その場で描いて線が 1 コマ遅れないようにする。
      flushSync(() => {
        setSize(g.height);
        setLines(next);
      });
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

    const drawNow = () => {
      if (frame.current) cancelAnimationFrame(frame.current);
      draw();
    };

    return { syncFromText, syncFromTimeline, schedule, drawNow, isEcho };
  }, [timelineRef]);

  // スクロール・大きさの変化で連動し、線を引き直す。
  useEffect(() => {
    const tl = timelineRef.current;
    const gutter = gutterRef.current;
    const body = transcriptBody(gutter);
    if (!tl || !body || !gutter) return;
    const onText = () => {
      if (!api.isEcho(body)) api.syncFromText();
      api.drawNow();
    };
    const onLine = () => {
      if (!api.isEcho(tl)) api.syncFromTimeline();
      api.drawNow();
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
            data-leader={line.id}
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
