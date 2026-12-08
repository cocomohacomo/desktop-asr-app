import type {
  Command,
  CommandResult,
  DocumentView,
  WaveformLane,
  WaveformView,
} from "@desktop-asr/contract";
import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type UIEvent,
} from "react";
import { Link2, Link2Off, PanelRightClose } from "lucide-react";
import { formatShort } from "../app/format.ts";
import type { WaveformSyncMode } from "../app/waveformSync.ts";
import { IconButton } from "./IconButton.tsx";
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
  onCollapse?: () => void;
  onCommand: (command: Command) => Promise<CommandResult | unknown>;
}

function formatSample(samples: number, rate: number): string {
  const total = Math.max(0, Math.floor(samples / rate));
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

const PX_PER_SECOND = 18;
const PX_PER_BAR = 4;
const MAX_BUCKETS = 8192;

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
  onCollapse,
  onCommand,
}: WaveformProps) {
  const total = document?.audio?.totalSamples ?? 1;
  const rate = document?.audio?.sampleRate ?? 16_000;
  const scrollRef = useRef<HTMLDivElement>(null);
  const requestId = useRef(1);
  const requestedBuckets = useRef(0);
  const ignoreScroll = useRef(false);
  const [draft, setDraft] = useState<DraftMode>(null);
  const [boundaryError, setBoundaryError] = useState<string | null>(null);
  const dragKind = useRef<"none" | "boundary" | "range">("none");
  const [view, setView] = useState({ top: 0, height: 0 });
  const seconds = total / rate;
  const laneHeight = Math.max(view.height, Math.round(seconds * PX_PER_SECOND));
  const wantBuckets = Math.min(
    MAX_BUCKETS,
    Math.max(120, Math.round(laneHeight / PX_PER_BAR)),
  );

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const measure = () =>
      setView({ top: el.scrollTop, height: el.clientHeight });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (!document?.audio) return;
    if (
      peaks &&
      waveform?.state === "ready" &&
      requestedBuckets.current === wantBuckets
    ) {
      return;
    }
    requestedBuckets.current = wantBuckets;
    const id = requestId.current;
    requestId.current += 1;
    void onCommand({
      type: "RequestWaveform",
      requestId: id,
      from: 0,
      to: document.audio.totalSamples,
      buckets: wantBuckets,
      perChannel: false,
    });
  }, [document, waveform?.state, peaks, onCommand, wantBuckets]);

  useEffect(() => {
    if (syncMode !== "synced" || !scrollRef.current) return;
    const el = scrollRef.current;
    const ratio = Math.min(1, playbackPosition / total);
    ignoreScroll.current = true;
    el.scrollTop = Math.max(0, ratio * el.scrollHeight - el.clientHeight / 2);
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
    const el = event.currentTarget;
    setView({ top: el.scrollTop, height: el.clientHeight });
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

  const peakPath = useMemo(() => {
    if (!peaks || buckets === 0) return null;
    const parts: string[] = [];
    for (let i = 0; i < buckets; i += 1) {
      const amp = Math.max(
        Math.abs(peaks.max[i] ?? 0),
        Math.abs(peaks.min[i] ?? 0),
      );
      const w = Math.max(1, Math.sqrt(amp) * 100);
      parts.push(`M${(50 - w / 2).toFixed(1)} ${i}h${w.toFixed(1)}v0.6h-${w.toFixed(1)}z`);
    }
    return parts.join("");
  }, [peaks, buckets]);
  const tickStep = seconds > 1800 ? 60 : seconds > 300 ? 15 : 5;
  const ticks: number[] = [];
  for (let t = 0; t <= seconds; t += tickStep) ticks.push(t);
  const fromSample = laneHeight > 0 ? (view.top / laneHeight) * total : 0;
  const toSample =
    laneHeight > 0
      ? Math.min(total, ((view.top + view.height) / laneHeight) * total)
      : total;

  return (
    <aside className={styles.pane} aria-label="縦型波形">
      <div className={styles.header}>
        <h2 className={styles.title}>波形</h2>
        {syncMode === "synced" ? (
          <span className={styles.sync}>
            <Link2 size={14} aria-hidden="true" />
            同期中
          </span>
        ) : (
          <button type="button" className={styles.resync} onClick={onResync}>
            <Link2Off size={14} aria-hidden="true" />
            同期に戻す
          </button>
        )}
        <span className={styles.spacer} />
        {onCollapse && (
          <IconButton
            icon={PanelRightClose}
            label="波形を隠す（Ctrl+2）"
            onClick={onCollapse}
          />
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
        aria-label="波形。クリックで再生位置を移動。境界をドラッグ、または Shift+ドラッグで範囲を再認識"
      >
        <div className={styles.lane} style={{ height: `${laneHeight}px` }}>
          {document?.audio &&
            ticks.map((t) => (
              <span
                key={t}
                className={styles.tick}
                style={{ top: `${((t * rate) / total) * 100}%` }}
              >
                {formatShort(t * rate, rate)}
              </span>
            ))}
          <div className={styles.axis} />
          {peakPath && (
            <svg
              className={styles.peaks}
              viewBox={`0 0 100 ${buckets}`}
              preserveAspectRatio="none"
              aria-hidden="true"
            >
              <path d={peakPath} />
            </svg>
          )}
          {chunks.map((chunk, index) => (
            <span
              key={chunk.id}
              className={styles.chunkLabel}
              style={{ top: `${(chunk.end / total) * 100}%` }}
            >
              C{String(index + 1).padStart(2, "0")}
            </span>
          ))}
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
              aria-label={`チャンク境界 ${formatSample(chunk.end, rate)}`}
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
        </div>
        {(boundaryError || draft || waveform?.state === "preparing" || waveform?.state === "failed") && (
          <div className={styles.note}>
            {boundaryError
              ? boundaryError
              : draft
                ? "Enter で確定 / Esc で取消"
                : waveform?.state === "preparing"
                  ? "波形を準備中…"
                  : waveform?.reason ?? "波形の取得に失敗"}
          </div>
        )}
      </div>
      <div className={styles.footer}>
        {document?.audio ? (
          <>
            表示範囲{" "}
            <span className={styles.range}>
              {formatShort(fromSample, rate)} – {formatShort(toSample, rate)}
            </span>
          </>
        ) : (
          "音声なし"
        )}
      </div>
    </aside>
  );
}
