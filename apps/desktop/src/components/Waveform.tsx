import type {
  Command,
  CommandResult,
  DocumentView,
  WaveformLane,
  WaveformView,
} from "@desktop-asr/contract";
import {
  useEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type UIEvent,
} from "react";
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
  onCommand: (command: Command) => Promise<CommandResult | unknown>;
}

function formatSample(samples: number, rate: number): string {
  const total = Math.max(0, Math.floor(samples / rate));
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

type DraftMode =
  | { kind: "boundary"; chunkId: string; to: number; original: number }
  | { kind: "range"; from: number; to: number }
  | null;

/** Editor / Vertical waveform（APP-03 Seek / APP-05 境界・範囲）。 */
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
  const [draft, setDraft] = useState<DraftMode>(null);
  const [boundaryError, setBoundaryError] = useState<string | null>(null);
  const dragKind = useRef<"none" | "boundary" | "range">("none");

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

  const sampleAtClientY = (clientY: number): number => {
    const el = scrollRef.current;
    if (!el) return 0;
    const rect = el.getBoundingClientRect();
    const y = clientY - rect.top + el.scrollTop;
    const height = Math.max(1, el.scrollHeight);
    return Math.round(Math.min(1, Math.max(0, y / height)) * total);
  };

  const onScroll = (event: UIEvent<HTMLDivElement>) => {
    if (ignoreScroll.current) return;
    if (event.currentTarget.scrollTop === 0 && syncMode === "synced") return;
    onUserScroll();
  };

  const commitDraft = async () => {
    if (!draft) return;
    setBoundaryError(null);
    if (draft.kind === "boundary") {
      const result = await onCommand({
        type: "MoveChunkBoundary",
        chunkId: draft.chunkId,
        to: draft.to,
      });
      if (
        result &&
        typeof result === "object" &&
        "status" in result &&
        result.status === "rejected" &&
        "message" in result
      ) {
        setBoundaryError(String(result.message ?? "境界を動かせません"));
        return;
      }
    } else {
      const from = Math.min(draft.from, draft.to);
      const to = Math.max(draft.from, draft.to);
      const result = await onCommand({
        type: "ReRecognizeRange",
        from,
        to,
      });
      if (
        result &&
        typeof result === "object" &&
        "status" in result &&
        result.status === "rejected" &&
        "message" in result
      ) {
        setBoundaryError(String(result.message ?? "範囲を再認識できません"));
        return;
      }
    }
    setDraft(null);
  };

  const cancelDraft = () => {
    setDraft(null);
    setBoundaryError(null);
    dragKind.current = "none";
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!draft) return;
    if (event.key === "Enter") {
      event.preventDefault();
      void commitDraft();
    }
    if (event.key === "Escape") {
      event.preventDefault();
      cancelDraft();
    }
    if (draft.kind === "boundary" && event.key === "ArrowUp") {
      event.preventDefault();
      setDraft({
        ...draft,
        to: Math.max(0, draft.to - rate / 10),
      });
    }
    if (draft.kind === "boundary" && event.key === "ArrowDown") {
      event.preventDefault();
      setDraft({
        ...draft,
        to: Math.min(total, draft.to + rate / 10),
      });
    }
  };

  const onCanvasClick = (event: MouseEvent<HTMLDivElement>) => {
    if (dragKind.current !== "none") return;
    if ((event.target as HTMLElement).dataset.boundary === "1") return;
    const position = sampleAtClientY(event.clientY);
    void onCommand({ type: "Seek", position });
  };

  const onBoundaryPointerDown = (
    event: MouseEvent<HTMLButtonElement>,
    chunkId: string,
    original: number,
  ) => {
    event.preventDefault();
    event.stopPropagation();
    dragKind.current = "boundary";
    setBoundaryError(null);
    setDraft({ kind: "boundary", chunkId, to: original, original });
  };

  const onPointerMove = (event: MouseEvent<HTMLDivElement>) => {
    if (dragKind.current === "boundary" && draft?.kind === "boundary") {
      setDraft({ ...draft, to: sampleAtClientY(event.clientY) });
    }
    if (dragKind.current === "range" && draft?.kind === "range") {
      setDraft({ ...draft, to: sampleAtClientY(event.clientY) });
    }
  };

  const onPointerUp = () => {
    if (dragKind.current === "range" || dragKind.current === "boundary") {
      // 仮境界 / 範囲は Enter で確定（16.23.6）
      dragKind.current = "none";
    }
  };

  const onRangeStart = (event: MouseEvent<HTMLDivElement>) => {
    if ((event.target as HTMLElement).dataset.boundary === "1") return;
    if (event.shiftKey) {
      event.preventDefault();
      dragKind.current = "range";
      const at = sampleAtClientY(event.clientY);
      setBoundaryError(null);
      setDraft({ kind: "range", from: at, to: at });
    }
  };

  const playTop = (playbackPosition / total) * 100;
  const persistTop = (persistedUntil / total) * 100;
  const captureTop = (capturedUntil / total) * 100;
  const buckets = peaks?.max.length ?? 0;
  const chunks = document?.chunks ?? [];

  const draftTop =
    draft?.kind === "boundary"
      ? (draft.to / total) * 100
      : draft?.kind === "range"
        ? (Math.min(draft.from, draft.to) / total) * 100
        : null;
  const draftHeight =
    draft?.kind === "range"
      ? (Math.abs(draft.to - draft.from) / total) * 100
      : null;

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
        tabIndex={0}
        onScroll={onScroll}
        onClick={onCanvasClick}
        onMouseDown={onRangeStart}
        onMouseMove={onPointerMove}
        onMouseUp={onPointerUp}
        onKeyDown={onKeyDown}
        role="application"
        aria-label="波形キャンバス。クリックで Seek。境界ハンドルまたは Shift+ドラッグで再認識"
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
        {chunks.slice(0, -1).map((chunk) => {
          const provisional =
            draft?.kind === "boundary" && draft.chunkId === chunk.id
              ? draft.to
              : chunk.end;
          return (
            <button
              key={chunk.id}
              type="button"
              data-boundary="1"
              className={styles.boundary}
              style={{ top: `${(provisional / total) * 100}%` }}
              title={`境界 ${formatSample(provisional, rate)}`}
              aria-label={`Chunk 境界 ${chunk.id}`}
              onMouseDown={(e) =>
                onBoundaryPointerDown(e, chunk.id, chunk.end)
              }
            />
          );
        })}
        {draft?.kind === "range" && draftTop != null && draftHeight != null && (
          <div
            className={styles.rangeDraft}
            style={{ top: `${draftTop}%`, height: `${draftHeight}%` }}
          />
        )}
        {draft?.kind === "boundary" && draftTop != null && (
          <div
            className={styles.boundaryDraft}
            style={{ top: `${draftTop}%` }}
          />
        )}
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
          {boundaryError
            ? boundaryError
            : draft
              ? "Enter で確定 / Esc で取消"
              : waveform?.state === "preparing"
                ? "波形を準備中…"
                : waveform?.state === "failed"
                  ? waveform.reason ?? "波形の取得に失敗"
                  : "クリック Seek · 境界ドラッグ · Shift+範囲"}
        </div>
      </div>
    </aside>
  );
}
