import type { StreamEvent, WaveformLane } from "@desktop-asr/contract";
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
  peaks: WaveformLane[];
  peaksRequestId: number | null;
}

const EMPTY: StreamVisuals = {
  playbackPosition: 0,
  inputLevel: 0,
  inputLevels: [],
  capturedUntil: 0,
  persistedUntil: 0,
  peaks: [],
  peaksRequestId: null,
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
          latest.inputLevels = event.channels.map(levelFraction);
          latest.inputLevel = Math.max(0, ...latest.inputLevels);
          break;
        case "RecordingHead":
          latest.capturedUntil = event.capturedUntil;
          latest.persistedUntil = event.persistedUntil;
          break;
        case "WaveformPeaks":
          latest.peaks = [...event.lanes];
          latest.peaksRequestId = event.requestId;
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
