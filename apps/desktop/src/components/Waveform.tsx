import type {
  Command,
  DocumentView,
  WaveformLane,
  WaveformView,
} from "@desktop-asr/contract";
import { useEffect, useRef, type UIEvent } from "react";
import type { WaveformSyncMode } from "../app/waveformSync.ts";
import styles from "./Waveform.module.css";

export interface WaveformProps {
  document: DocumentView | null;
  waveform: WaveformView | null;
  peaks: WaveformLane | null;
  playbackPosition: number;
  capturedUntil: number;
  persistedUntil: number;
  recording: boolean;
  syncMode: WaveformSyncMode;
  onUserScroll: () => void;
  onResync: () => void;
  onCommand: (command: Command) => Promise<unknown>;
}

function formatSample(samples: number, rate: number): string {
  const total = Math.max(0, Math.floor(samples / rate));
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

/** Editor / Vertical waveform（APP-03 / Stream / AT-022）。 */
export function Waveform({
  document,
  waveform,
  peaks,
  playbackPosition,
  capturedUntil,
  persistedUntil,
  recording,
  syncMode,
  onUserScroll,
  onResync,
  onCommand,
}: WaveformProps) {
  const total = document?.audio?.totalSamples ?? 1;
  const rate = document?.audio?.sampleRate ?? 16_000;
  const scrollRef = useRef<HTMLDivElement>(null);
  const requestId = useRef(1);
  const ignoreScroll = useRef(false);

  useEffect(() => {
    if (!document?.audio) return;
    if (waveform?.state === "ready" && peaks) return;
    const id = requestId.current;
    requestId.current += 1;
    void onCommand({
      type: "RequestWaveform",
      requestId: id,
      from: 0,
      to: document.audio.totalSamples,
      buckets: 120,
      perChannel: false,
    });
  }, [document, waveform?.state, peaks, onCommand]);

  useEffect(() => {
    if (syncMode !== "synced" || !scrollRef.current) return;
    const el = scrollRef.current;
    const max = Math.max(1, el.scrollHeight - el.clientHeight);
    const ratio = Math.min(1, playbackPosition / total);
    ignoreScroll.current = true;
    el.scrollTop = ratio * max;
    requestAnimationFrame(() => {
      ignoreScroll.current = false;
    });
  }, [playbackPosition, syncMode, total]);

  const onScroll = (event: UIEvent<HTMLDivElement>) => {
    if (ignoreScroll.current) return;
    if (event.currentTarget.scrollTop === 0 && syncMode === "synced") return;
    onUserScroll();
  };

  const playTop = (playbackPosition / total) * 100;
  const persistTop = (persistedUntil / total) * 100;
  const captureTop = (capturedUntil / total) * 100;
  const buckets = peaks?.max.length ?? 0;

  return (
    <aside className={styles.pane} aria-label="縦型波形">
      <div className={styles.header}>
        <span>
          波形 · {syncMode === "synced" ? "本文に同期" : "独立スクロール"}
        </span>
        {syncMode === "independent" && (
          <button type="button" className={styles.resync} onClick={onResync}>
            同期に戻す
          </button>
        )}
      </div>
      <div
        ref={scrollRef}
        className={styles.canvas}
        onScroll={onScroll}
      >
        <div className={styles.lane}>
          {peaks &&
            Array.from({ length: buckets }, (_, i) => {
              const amp = Math.max(
                Math.abs(peaks.max[i] ?? 0),
                Math.abs(peaks.min[i] ?? 0),
              );
              const width = Math.max(8, Math.round(amp * 100));
              return (
                <div
                  key={i}
                  className={styles.peak}
                  style={{
                    top: `${(i / Math.max(buckets, 1)) * 100}%`,
                    width: `${width}%`,
                  }}
                />
              );
            })}
        </div>
        {recording && (
          <>
            <div
              className={styles.persistMark}
              style={{ top: `${persistTop}%` }}
              title={`永続化 ${formatSample(persistedUntil, rate)}`}
            />
            <div
              className={styles.unpersisted}
              style={{
                top: `${persistTop}%`,
                height: `${Math.max(0, captureTop - persistTop)}%`,
              }}
              title="未永続化区間"
            />
            <div
              className={styles.headMark}
              style={{ top: `${captureTop}%` }}
              title={`録音先頭 ${formatSample(capturedUntil, rate)}`}
            />
          </>
        )}
        <div
          className={styles.playhead}
          style={{ top: `${playTop}%` }}
          title={`再生 ${formatSample(playbackPosition, rate)}`}
        />
        <div className={styles.note}>
          {waveform?.state === "preparing"
            ? "波形を準備中…"
            : waveform?.state === "failed"
              ? waveform.reason ?? "波形の取得に失敗"
              : "上→下に時間進行"}
        </div>
      </div>
    </aside>
  );
}
