import type { DocumentView, SegmentView } from "@desktop-asr/contract";
import {
  useEffect,
  useImperativeHandle,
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
  segmentScroll,
  speakerColorIndex,
  timelineY,
} from "../app/timelineView.ts";
import { glide } from "../app/glide.ts";
import { firstNot, isSkipped, ROW_GROUP_ATTR, rowGroupAt } from "../app/rowGroups.ts";
import type React from "react";
import { flushSync } from "react-dom";
import { TIMELINE_SCROLLED_EVENT } from "./Timeline.tsx";
import styles from "./LeaderLines.module.css";

export interface LeaderLinesProps {
  document: DocumentView | null;
  zoom: number;
  /** タイムラインのスクロール要素。 */
  timelineRef: RefObject<HTMLDivElement | null>;
  /** 本文とタイムラインのスクロールを連動させる。再生中はタイムラインだけが再生に合わせて動くので切る。 */
  linked: boolean;
  /** 本文のカーソルが移ったら、そのセグメントをタイムラインの中央に置く（タイムライン編集中は置かない）。 */
  centering: boolean;
  activeSegmentId: string | null;
  selectedSegments: ReadonlySet<string>;
  apiRef?: RefObject<LeaderLinesApi | null>;
}

export interface LeaderLinesApi {
  /** セグメントをタイムラインの中央に置く（検索など、カーソルを移さずに見せるとき）。 */
  center: (segmentId: string) => void;
}

/** カーソルを移してからこの間（ミリ秒）の本文のスクロールは、カーソルを見せるためのものとみなす。 */
const CARET_SCROLL_MS = 1000;
/** そのスクロールが続いているとみなす間（ミリ秒）。 */
const CARET_SCROLL_GAP_MS = 200;
/** 文字を打ってからこの間（ミリ秒）のカーソルの動きは、移したとはみなさない。 */
const TYPING_MS = 300;

/** 帯の右端からガターまで（タイムラインの中に引く長さ、px）。本文側も同じ長さだけ水平に引く。 */
const STUB = 7;
/** 斜めに引く幅（px）。その右端（本文側の折れ点）にタイムラインの外枠と同じ色の縦線を引き、
 *  タイムラインが厚みを持って浮き出しているように見せる。 */
const SLANT = 28;
/** ガターの幅（px）= 斜め + 本文側の水平。 */
const WIDTH = SLANT + STUB;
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
  body: HTMLElement,
  segments: readonly SegmentView[],
  indexOf: ReadonlyMap<string, number>,
  y: number,
): number {
  const group = rowGroupAt(body, indexOf, y);
  return firstNot(group.start, group.end, (i) => {
    const box = segmentBox(segments[i]!.id);
    return box !== null && box.bottom <= y;
  });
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
 * - 本文のカーソルが別の発話へ移ったら、その発話をタイムラインの中央に置く。利用者が本文かタイムラインを
 *   スクロールするまで、そこに留める（打った文字・カーソルを追うスクロールでは動かさない）。
 */
export function LeaderLines({
  document,
  zoom,
  timelineRef,
  linked,
  centering,
  activeSegmentId,
  selectedSegments,
  apiRef,
}: LeaderLinesProps) {
  const gutterRef = useRef<HTMLDivElement>(null);
  const [lines, setLines] = useState<Line[]>([]);
  const [size, setSize] = useState(0);
  const segments = useMemo(() => document?.segments ?? [], [document]);
  const indexOf = useMemo(() => new Map(segments.map((s, i) => [s.id, i] as const)), [segments]);
  const rate = document?.audio?.sampleRate ?? 16_000;
  const pps = pxPerSecond(zoom);
  const colors = useMemo(
    () => speakerColorIndex(document?.speakers ?? []),
    [document?.speakers],
  );

  const state = useRef({
    linked,
    centering,
    segments,
    indexOf,
    rate,
    pps,
    colors,
    activeSegmentId,
    selectedSegments,
  });
  state.current = { linked, centering, segments, indexOf, rate, pps, colors, activeSegmentId, selectedSegments };
  /** こちらで動かしたスクロール位置（その scroll イベントは連動させない）。 */
  const expected = useRef(new Map<HTMLElement, number>());
  const frame = useRef(0);
  /** タイムラインの中央に留めている発話。 */
  const pinned = useRef<string | null>(null);

  const api = useMemo(() => {
    const setScroll = (el: HTMLElement, top: number) => {
      const before = el.scrollTop;
      el.scrollTop = top;
      expected.current.set(el, el.scrollTop);
      if (el === timelineRef.current && el.scrollTop !== before) {
        el.dispatchEvent(new Event(TIMELINE_SCROLLED_EVENT));
      }
    };

    let stopGlide = () => {};
    /** これより前の本文のスクロールは、カーソルを追うもの。 */
    let caretScrollUntil = 0;
    /** 中央に留めていた所から連動へ戻るときのずれ。一度に詰めず、スクロールしながら無くす。 */
    let slack: number | null = 0;
    const follow = (el: HTMLElement, top: number) => {
      slack ??= el.scrollTop - top;
      slack = Math.abs(slack) < 1 ? 0 : slack * 0.8;
      setScroll(el, top + slack);
    };

    const place = (smooth: boolean) => {
      const { linked, centering, segments, indexOf, rate, pps } = state.current;
      const tl = timelineRef.current;
      const segment = segments[indexOf.get(pinned.current ?? "") ?? -1];
      if (!linked || !centering || !tl || !segment) return false;
      stopGlide();
      const top = segmentScroll(segment, rate, pps, tl.clientHeight, tl.scrollHeight);
      if (Math.abs(top - tl.scrollTop) < 1) return true;
      if (smooth) stopGlide = glide(tl.scrollTop, top, (at) => setScroll(tl, at));
      else setScroll(tl, top);
      return true;
    };
    const center = (segmentId: string) => {
      const { linked, centering } = state.current;
      if (!linked || !centering) return;
      pinned.current = segmentId;
      caretScrollUntil = performance.now() + CARET_SCROLL_MS;
      place(true);
    };
    /** 中央に留めるのをやめ、本文との連動に戻す。 */
    const release = () => {
      if (pinned.current === null) return;
      stopGlide();
      pinned.current = null;
      slack = null;
    };
    /** カーソルを追う本文のスクロールか。 */
    const isCaretScroll = () => {
      const now = performance.now();
      if (pinned.current === null || now > caretScrollUntil) return false;
      caretScrollUntil = Math.max(caretScrollUntil, now + CARET_SCROLL_GAP_MS);
      return true;
    };
    /** 利用者が自分でスクロールし始めた。 */
    const userScrolls = () => {
      caretScrollUntil = 0;
    };
    const caretMoved = () => {
      caretScrollUntil = performance.now() + CARET_SCROLL_MS;
    };
    /** 大きさ・拡大率・文書が変わったとき: 留めている発話があればそれを、無ければ本文を基準に合わせ直す。 */
    const settle = () => {
      if (place(false)) return;
      slack = 0;
      syncFromText();
    };

    /**
     * 本文・タイムラインを合わせる基準の高さ（表示範囲の上からの割合 0〜1）。ふだんは中央（0.5）。
     * 端に近づくと基準を端へ寄せ、いちばん上（下）では 0（1）にする。中央のままだと、本文の先頭（末尾）を
     * 出したときにタイムラインの始端（終端）が画面の外に残り、最初（最後）の発話の引出線が切れるため。
     * `scroller` は位置を見る側（本文から合わせるときは本文、タイムラインから合わせるときはタイムライン）。
     */
    const anchorRatio = (scroller: HTMLElement) => {
      const height = scroller.clientHeight;
      if (height <= 0) return 0.5;
      const half = height / 2;
      const max = Math.max(0, scroller.scrollHeight - height);
      const fromTop = scroller.scrollTop;
      const fromBottom = max - scroller.scrollTop;
      const offset =
        fromTop <= fromBottom ? Math.min(fromTop, half) : height - Math.min(fromBottom, half);
      return offset / height;
    };

    /** 表示範囲の上から割合 `ratio` の高さ（画面上の y）。本文とタイムラインで同じ割合を使う。 */
    const anchorY = (el: HTMLElement, ratio: number) =>
      el.getBoundingClientRect().top + el.clientTop + el.clientHeight * ratio;

    /** 帯の引出線の起点（タイムラインの中身の上端からの y）。 */
    const bandY = (segment: SegmentView, rate: number, pps: number) => {
      const top = timelineY(segment.start, rate, pps);
      const bottom = timelineY(segment.end, rate, pps);
      return top + Math.min(4, (bottom - top) / 2);
    };

    /**
     * 本文の同じ行に並ぶ発話のまとまり [start, next)。1 行目の高さが同じ発話を 1 つの行として扱う。
     * 同じ行の発話どうしで割合を取ると幅が 0 になり、行をまたぐたびにタイムラインが跳ぶため。
     */
    const lineGroup = (segments: readonly SegmentView[], i: number) => {
      const line = segmentBox(segments[i]!.id)?.firstLine;
      if (line === undefined) return null;
      const same = (k: number) => {
        const box = segmentBox(segments[k]!.id);
        return box !== null && Math.abs(box.firstLine - line) < 2;
      };
      let start = i;
      while (start > 0 && same(start - 1)) start -= 1;
      let next = i + 1;
      while (next < segments.length && same(next)) next += 1;
      return { start, next, line };
    };

    /**
     * 本文の中央にある行の引出線が水平になるようにタイムラインを動かす。
     * 行と次の行のあいだは、行の先頭の発話どうしの帯の位置を割合で補って滑らかにつなぐ。
     */
    const syncFromText = () => {
      const { linked, segments, indexOf, rate, pps } = state.current;
      if (!linked) return;
      const tl = timelineRef.current;
      const body = transcriptBody(gutterRef.current);
      if (!tl || !body || segments.length === 0) return;
      const ratio = anchorRatio(body);
      const anchor = anchorY(body, ratio);
      const place = rowGroupAt(body, indexOf, anchor);
      const lo = firstNot(place.start, place.end, (i) => {
        const box = segmentBox(segments[i]!.id);
        return box !== null && box.firstLine <= anchor;
      });
      const group = lineGroup(segments, Math.max(0, lo - 1));
      if (!group) return;
      const ya = bandY(segments[group.start]!, rate, pps);
      let target: number;
      if (lo === 0 || group.next >= segments.length) {
        // 先頭の行より上・最後の行より下は、そのままの差だけずらす。
        target = ya + (anchor - group.line);
      } else {
        const b = segmentBox(segments[group.next]!.id);
        if (!b) return;
        const yb = bandY(segments[group.next]!, rate, pps);
        const span = b.firstLine - group.line;
        const t = span <= 0 ? 0 : Math.min(1, Math.max(0, (anchor - group.line) / span));
        target = ya + (yb - ya) * t;
      }
      follow(tl, target - (anchorY(tl, ratio) - tl.getBoundingClientRect().top - tl.clientTop));
    };

    /** タイムラインの中央の高さにある帯から本文の行を中央へ動かす（syncFromText の逆）。 */
    const syncFromTimeline = () => {
      const { linked, segments, rate, pps } = state.current;
      if (!linked) return;
      const tl = timelineRef.current;
      const body = transcriptBody(gutterRef.current);
      if (!tl || !body || segments.length === 0) return;
      const ratio = anchorRatio(tl);
      const anchor = anchorY(body, ratio);
      const t = tl.getBoundingClientRect();
      const y = tl.scrollTop + (anchorY(tl, ratio) - t.top - tl.clientTop);
      let lo = 0;
      let hi = segments.length;
      while (lo < hi) {
        const mid = (lo + hi) >> 1;
        if (bandY(segments[mid]!, rate, pps) <= y) lo = mid + 1;
        else hi = mid;
      }
      const group = lineGroup(segments, Math.max(0, lo - 1));
      if (!group) return;
      const ya = bandY(segments[group.start]!, rate, pps);
      let target: number;
      if (lo === 0 || group.next >= segments.length) {
        target = group.line + (y - ya);
      } else {
        const b = segmentBox(segments[group.next]!.id);
        if (!b) return;
        const yb = bandY(segments[group.next]!, rate, pps);
        const ratio = yb <= ya ? 0 : Math.min(1, Math.max(0, (y - ya) / (yb - ya)));
        target = group.line + (b.firstLine - group.line) * ratio;
      }
      follow(body, body.scrollTop + (target - anchor));
    };

    const draw = () => {
      frame.current = 0;
      const { segments, indexOf, rate, pps, colors, activeSegmentId, selectedSegments } =
        state.current;
      const gutter = gutterRef.current;
      const tl = timelineRef.current;
      const body = transcriptBody(gutter);
      if (!gutter || !tl || !body) return;
      const g = gutter.getBoundingClientRect();
      const b = body.getBoundingClientRect();
      const t = tl.getBoundingClientRect();
      const next: Line[] = [];
      let shown: HTMLElement | null | undefined;
      for (
        let i = firstSegmentBelow(body, segments, indexOf, b.top);
        i < segments.length && next.length < MAX_LINES;
        i += 1
      ) {
        const segment = segments[i]!;
        const group = window.document
          .getElementById(`segment-${segment.id}`)
          ?.closest<HTMLElement>(`[${ROW_GROUP_ATTR}]`);
        if (group && group !== shown && isSkipped(group)) {
          // まだ表示されていない（離れた所へ移った直後）。中を読むと 1 つずつ配置を計算させて
          // 移動が遅くなるので飛ばす。表示されたら知らせが来て引き直す。
          if (group.getBoundingClientRect().top > b.bottom) break;
          const last = [...group.querySelectorAll<HTMLElement>("[data-segment]")].at(-1);
          i = Math.max(i, indexOf.get(last?.dataset.segment ?? "") ?? i);
          continue;
        }
        shown = group;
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
          d: `M${-STUB} ${(clamped - g.top).toFixed(1)}H0${leaderPath(clamped - g.top, box.firstLine - g.top, SLANT)}H${WIDTH}`,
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

    return {
      syncFromText,
      syncFromTimeline,
      schedule,
      drawNow,
      isEcho,
      settle,
      center,
      release,
      isCaretScroll,
      userScrolls,
      caretMoved,
    };
  }, [timelineRef]);

  // スクロール・大きさの変化で連動し、線を引き直す。
  useEffect(() => {
    const tl = timelineRef.current;
    const gutter = gutterRef.current;
    const body = transcriptBody(gutter);
    if (!tl || !body || !gutter) return;
    const onText = () => {
      if (!api.isEcho(body) && !api.isCaretScroll()) {
        api.release();
        api.syncFromText();
      }
      api.drawNow();
    };
    const onLine = () => {
      if (!api.isEcho(tl)) {
        api.release();
        api.syncFromTimeline();
      }
      api.drawNow();
    };
    body.addEventListener("scroll", onText, { passive: true });
    tl.addEventListener("scroll", onLine, { passive: true });
    // スクロールバーは、本文の中身ではなく枠そのものを押したことになる。
    const onPress = (event: Event) => {
      if (event.target === body) api.userScrolls();
    };
    body.addEventListener("wheel", api.userScrolls, { passive: true });
    body.addEventListener("touchmove", api.userScrolls, { passive: true });
    body.addEventListener("pointerdown", onPress);
    let typedAt = -Infinity;
    const onInput = () => {
      typedAt = performance.now();
    };
    const onSelection = () => {
      const node = window.getSelection()?.focusNode;
      if (!node || !body.contains(node)) return;
      const { activeSegmentId } = state.current;
      const at = (node instanceof Element ? node : node.parentElement)?.closest("[data-segment]");
      const typing = performance.now() - typedAt < TYPING_MS;
      // 検索で別の所を見た後・スクロールした後に、同じ発話の中でカーソルを移した。
      if (!typing && activeSegmentId && at?.id === `segment-${activeSegmentId}` && pinned.current !== activeSegmentId) {
        api.center(activeSegmentId);
      } else api.caretMoved();
    };
    body.addEventListener("input", onInput);
    window.document.addEventListener("selectionchange", onSelection);
    const resize = new ResizeObserver(() => {
      api.settle();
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
    // 省かれていた段落が表示された。
    const onShown = () => api.schedule();
    body.addEventListener("contentvisibilityautostatechange", onShown);
    const fonts = window.document.fonts;
    const onFonts = () => api.schedule();
    fonts?.addEventListener?.("loadingdone", onFonts);
    return () => {
      body.removeEventListener("scroll", onText);
      body.removeEventListener("wheel", api.userScrolls);
      body.removeEventListener("touchmove", api.userScrolls);
      body.removeEventListener("pointerdown", onPress);
      body.removeEventListener("input", onInput);
      window.document.removeEventListener("selectionchange", onSelection);
      tl.removeEventListener("scroll", onLine);
      body.removeEventListener("contentvisibilityautostatechange", onShown);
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
    api.settle();
    api.schedule();
  }, [api, pps, segments]);

  useImperativeHandle(apiRef, () => ({ center: api.center }), [api]);
  // 再生・タイムライン編集が動かした後は、もう中央に留めない。
  useEffect(() => {
    if (!linked || !centering) api.release();
  }, [api, linked, centering]);
  useEffect(() => {
    if (activeSegmentId) api.center(activeSegmentId);
  }, [api, activeSegmentId]);

  // キャレット・選択の変化は線の濃さも変える。
  useEffect(() => {
    api.schedule();
  }, [api, activeSegmentId, selectedSegments]);

  return (
    <div
      ref={gutterRef}
      className={styles.gutter}
      style={{ "--leader-slant": `${SLANT}px`, "--leader-width": `${WIDTH}px` } as React.CSSProperties}
      aria-hidden="true"
      data-focus-hide
    >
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
