import type { SegmentView } from "@desktop-asr/contract";
import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import { followScroll, startedIndex, timelineY } from "./timelineView.ts";
import type { StreamStore } from "./useStreamVisuals.ts";

/** 目で追えるように、これだけの時間をかけて動かす（ミリ秒）。 */
const GLIDE_MS = 220;
/** 利用者がスクロールしている途中とみなす時間（ミリ秒）。 */
const SCROLLING_MS = 1500;

/**
 * 再生中、鳴っているセグメントをタイムラインの中央に置く（収まらなければ先頭を上端に）。
 * 利用者がタイムラインを動かしたら止め、鳴っている所が見える所へ戻るか、再生し直す・別のセグメントを鳴らすと再開する。
 */
export function useFollowPlayback(options: {
  scrollRef: RefObject<HTMLDivElement | null>;
  store: StreamStore;
  segments: readonly SegmentView[];
  rate: number;
  pps: number;
  playing: boolean;
  /** 鳴らす対象のセグメント（変わったら、動かすのを再開する）。 */
  target: string | null;
  /** 今は動かさない（ドラッグ・範囲を選んでいる間など）。 */
  held: () => boolean;
}): void {
  const latest = useRef(options);
  latest.current = options;
  const { scrollRef, store, playing, target, pps } = options;
  const place = useRef<((glide: boolean) => void) | null>(null);

  useEffect(() => {
    const el = scrollRef.current;
    if (!playing || !el) return;
    // 再生を始めた直後の置き場には、前の位置が残っている。
    const stale = store.get().playbackPosition;
    let started = false;
    let away = false;
    let scrolledAt = 0;
    let expected = el.scrollTop;
    let height = el.clientHeight;
    let shown: number | null = null;
    let frame = 0;
    const stop = () => {
      cancelAnimationFrame(frame);
      frame = 0;
    };
    const put = (top: number) => {
      el.scrollTop = top;
      expected = el.scrollTop;
    };
    const glideTo = (top: number) => {
      stop();
      const from = el.scrollTop;
      const begin = performance.now();
      const tick = () => {
        const t = Math.min(1, (performance.now() - begin) / GLIDE_MS);
        put(from + (top - from) * (1 - (1 - t) ** 3));
        frame = t < 1 ? requestAnimationFrame(tick) : 0;
      };
      tick();
    };
    const follow = (glide: boolean, force = false) => {
      const { segments, rate, pps, held } = latest.current;
      const at = store.get().playbackPosition;
      if (!started && at === stale) return;
      started = true;
      if (held()) return stop();
      const index = startedIndex(segments, at);
      const segment = segments[index];
      const key = segment?.start ?? -1;
      const y = timelineY(at, rate, pps);
      const visible = y >= el.scrollTop && y <= el.scrollTop + el.clientHeight;
      const changed = key !== shown;
      if (away) {
        if (!changed || !visible || performance.now() - scrolledAt < SCROLLING_MS) return;
        away = false;
      }
      // 動かしている途中は、次のセグメントへ移るまでそのまま。
      if (!changed && !force && (visible || frame)) return;
      shown = key;
      const top = followScroll({
        top: segment ? timelineY(segment.start, rate, pps) : y,
        bottom: segment ? timelineY(segment.end, rate, pps) : y,
        playhead: y,
        height: el.clientHeight,
        max: Math.max(0, el.scrollHeight - el.clientHeight),
      });
      if (Math.abs(top - el.scrollTop) < 1) return stop();
      const still = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
      if (glide && !still) glideTo(top);
      else {
        stop();
        put(top);
      }
    };
    const onScroll = () => {
      if (Math.abs(el.scrollTop - expected) <= 1.5) return;
      expected = el.scrollTop;
      // 窓の大きさが変わって端で詰められたのは、利用者の操作ではない。
      if (el.clientHeight !== height) return;
      stop();
      away = true;
      scrolledAt = performance.now();
    };
    const resize = new ResizeObserver(() => {
      if (el.clientHeight === height) return;
      height = el.clientHeight;
      if (!away) follow(false, true);
    });
    resize.observe(el);
    el.addEventListener("scroll", onScroll, { passive: true });
    const unsubscribe = store.subscribe(() => follow(true));
    place.current = (glide) => {
      if (!away) follow(glide, true);
    };
    return () => {
      stop();
      place.current = null;
      unsubscribe();
      resize.disconnect();
      el.removeEventListener("scroll", onScroll);
    };
  }, [playing, target, store, scrollRef]);

  // 拡大率を変えたら、その場で置き直す。
  useLayoutEffect(() => place.current?.(false), [pps]);
}
