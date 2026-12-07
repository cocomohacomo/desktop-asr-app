import type { StreamEvent, WaveformLane } from "@desktop-asr/contract";
import { useEffect, useRef, useState } from "react";
import type { Backend } from "../backend/index.ts";

export interface StreamVisuals {
  playbackPosition: number;
  inputLevel: number;
  capturedUntil: number;
  persistedUntil: number;
  peaks: WaveformLane | null;
  peaksRequestId: number | null;
}

const EMPTY: StreamVisuals = {
  playbackPosition: 0,
  inputLevel: 0,
  capturedUntil: 0,
  persistedUntil: 0,
  peaks: null,
  peaksRequestId: null,
};

/**
 * StreamEvent を ref に溜め、rAF で React state へ反映する（指示書 §3）。
 */
export function useStreamVisuals(backend: Backend): StreamVisuals {
  const latest = useRef({ ...EMPTY });
  const [visuals, setVisuals] = useState<StreamVisuals>(EMPTY);
  const raf = useRef<number | null>(null);

  useEffect(() => {
    const schedule = () => {
      if (raf.current != null) return;
      raf.current = requestAnimationFrame(() => {
        raf.current = null;
        setVisuals({ ...latest.current });
      });
    };

    const unsubscribe = backend.subscribeStream((event: StreamEvent) => {
      switch (event.type) {
        case "PlaybackPosition":
          latest.current.playbackPosition = event.position;
          break;
        case "InputLevel":
          latest.current.inputLevel = event.channels[0] ?? 0;
          break;
        case "RecordingHead":
          latest.current.capturedUntil = event.capturedUntil;
          latest.current.persistedUntil = event.persistedUntil;
          break;
        case "WaveformPeaks":
          latest.current.peaks = event.lanes[0] ?? null;
          latest.current.peaksRequestId = event.requestId;
          break;
        default:
          break;
      }
      schedule();
    });

    return () => {
      unsubscribe();
      if (raf.current != null) cancelAnimationFrame(raf.current);
    };
  }, [backend]);

  return visuals;
}
