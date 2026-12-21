import type { StreamEvent } from "@desktop-asr/contract";
import { useEffect, useMemo, useSyncExternalStore } from "react";
import type { Backend } from "../backend/index.ts";
import { levelFraction } from "./inputLevel.ts";

export interface StreamVisuals {
  playbackPosition: number;
  /** 入力レベルの最大のチャンネル（0〜1）。 */
  inputLevel: number;
  /** チャンネル別の入力レベル（0〜1）。 */
  inputLevels: number[];
  capturedUntil: number;
  persistedUntil: number;
}

const EMPTY: StreamVisuals = {
  playbackPosition: 0,
  inputLevel: 0,
  inputLevels: [],
  capturedUntil: 0,
  persistedUntil: 0,
};

/** 高頻度の StreamEvent の置き場。使う部品だけが購読し、画面全体は再描画しない。 */
export interface StreamStore {
  get(): StreamVisuals;
  subscribe(listener: () => void): () => void;
}

/** StreamEvent を溜め、rAF ごとに 1 回だけ購読者へ知らせる（指示書 §3）。 */
export function createStreamStore(): StreamStore & {
  apply(event: StreamEvent): void;
  dispose(): void;
} {
  let snapshot = EMPTY;
  let latest = { ...EMPTY };
  let raf: number | null = null;
  const listeners = new Set<() => void>();
  const flush = () => {
    raf = null;
    snapshot = latest;
    latest = { ...latest };
    for (const listener of listeners) listener();
  };
  return {
    get: () => snapshot,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    apply(event) {
      switch (event.type) {
        case "PlaybackPosition":
          latest.playbackPosition = event.position;
          break;
        case "InputLevel":
          // 配列は購読者が見るスナップショットになるので毎回新しく作る。最大値は同じ走査で求め、
          // 引数展開（チャンネル数ぶんの引数）を使わない（K-02）。
          {
            const levels: number[] = [];
            let max = 0;
            for (const channel of event.channels) {
              const level = levelFraction(channel);
              levels.push(level);
              if (level > max) max = level;
            }
            latest.inputLevels = levels;
            latest.inputLevel = max;
          }
          break;
        case "RecordingHead":
          latest.capturedUntil = event.capturedUntil;
          latest.persistedUntil = event.persistedUntil;
          break;
        default:
          return;
      }
      if (raf == null) raf = requestAnimationFrame(flush);
    },
    dispose() {
      if (raf != null) cancelAnimationFrame(raf);
      raf = null;
    },
  };
}

/** backend の StreamEvent を購読する置き場（backend ごとに 1 つ）。 */
export function useStreamStore(backend: Backend): StreamStore {
  const store = useMemo(() => createStreamStore(), [backend]);
  useEffect(() => {
    const unsubscribe = backend.subscribeStream((event) => store.apply(event));
    return () => {
      unsubscribe();
      store.dispose();
    };
  }, [backend, store]);
  return store;
}

/** 置き場の一部だけを読む。選んだ値が変わったときだけ再描画する。 */
export function useStreamValue<T>(
  store: StreamStore,
  select: (visuals: StreamVisuals) => T,
): T {
  return useSyncExternalStore(store.subscribe, () => select(store.get()));
}

/** 全部を読む（テスト・小さな画面向け）。 */
export function useStreamVisuals(backend: Backend): StreamVisuals {
  const store = useStreamStore(backend);
  return useStreamValue(store, (v) => v);
}
