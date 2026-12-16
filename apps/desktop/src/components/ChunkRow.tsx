import type {
  ChunkState,
  ChunkView,
  RepresentativeSpeakerView,
  SegmentView,
} from "@desktop-asr/contract";
import {
  ChevronDown,
  ChevronRight,
  CircleAlert,
  CircleCheck,
  CircleDashed,
  LoaderCircle,
  type LucideIcon,
} from "lucide-react";
import { memo, type MouseEvent } from "react";
import { excerpt } from "../app/chunkFeedback.ts";
import { formatShort } from "../app/format.ts";
import styles from "./ChunkList.module.css";

const STATE_INFO: Record<ChunkState, { label: string; icon: LucideIcon }> = {
  unrecognized: { label: "未認識", icon: CircleDashed },
  recognizing: { label: "認識中", icon: LoaderCircle },
  recognized: { label: "認識済み", icon: CircleCheck },
  error: { label: "認識エラー", icon: CircleAlert },
};

const STATE_CLASS: Record<ChunkState, string> = {
  unrecognized: "stateIdle",
  recognizing: "stateRunning",
  recognized: "stateDone",
  error: "stateError",
};

export function chunkName(index: number): string {
  return `チャンク ${String(index + 1).padStart(2, "0")}`;
}

/** 行の id（一覧の aria-activedescendant から指す）。 */
export function chunkRowId(chunkId: string): string {
  return `chunk-row-${chunkId}`;
}

function speakerLabel(
  speaker: RepresentativeSpeakerView,
  names: ReadonlyMap<string, string>,
): string {
  switch (speaker.kind) {
    case "single":
      return names.get(speaker.id) ?? "話者";
    case "mixed":
      return `複数（${speaker.ids.length}）`;
    case "unknown":
      return "不明";
  }
}

function segmentSpeaker(
  segment: SegmentView,
  names: ReadonlyMap<string, string>,
): string {
  const ids = [...new Set(segment.speakerSpans.map((s) => s.speakerId))];
  if (ids.length === 0 || ids[0] == null) return "話者なし";
  if (ids.length > 1) return `複数（${ids.length}）`;
  return names.get(ids[0]) ?? "話者";
}

export interface ChunkRowProps {
  chunk: ChunkView;
  index: number;
  segments: readonly SegmentView[];
  names: ReadonlyMap<string, string>;
  sampleRate: number;
  open: boolean;
  focused: boolean;
  checked: boolean;
  isLive: boolean;
  recordingTail: boolean;
  lockLabel: string | null;
  partialText: string | null;
  activeSegmentId: string | null;
  onRowClick: (index: number, chunkId: string, event: MouseEvent) => void;
  onToggleOpen: (chunkId: string, open: boolean) => void;
  onJumpToSegment?: (segmentId: string) => void;
}

/** チャンクの 1 行と、開いたときの発話（R2）。ツリーの 1 段目と 2 段目（R7）。 */
export const ChunkRow = memo(function ChunkRow({
  chunk,
  index,
  segments,
  names,
  sampleRate: rate,
  open,
  focused,
  checked,
  isLive,
  recordingTail,
  lockLabel,
  partialText,
  activeSegmentId,
  onRowClick,
  onToggleOpen,
  onJumpToSegment,
}: ChunkRowProps) {
  const info = STATE_INFO[chunk.state];
  const Icon = info.icon;
  const Chevron = open ? ChevronDown : ChevronRight;
  const showPartial = isLive && partialText;
  return (
    <li
      id={chunkRowId(chunk.id)}
      data-chunk-id={chunk.id}
      className={styles.group}
      role="treeitem"
      aria-level={1}
      aria-selected={checked}
      aria-expanded={open}
      aria-label={`${chunkName(index)} ${formatShort(chunk.start, rate)}〜${formatShort(chunk.end, rate)} ${info.label}${segments.length > 0 ? ` ${segments.length} 発話` : ""}`}
    >
      <div
        className={[
          styles.item,
          focused ? styles.focused : "",
          checked ? styles.selected : "",
          isLive ? styles.liveItem : "",
        ]
          .filter(Boolean)
          .join(" ")}
        title={speakerLabel(chunk.representativeSpeaker, names)}
        onClick={(event) => onRowClick(index, chunk.id, event)}
      >
        <button
          type="button"
          className={styles.expand}
          aria-label={open ? "発話を閉じる" : "発話を開く"}
          tabIndex={-1}
          onClick={(event) => {
            event.stopPropagation();
            onToggleOpen(chunk.id, !open);
          }}
        >
          <Chevron size={14} aria-hidden="true" />
        </button>
        <div className={styles.meta}>
          <span className={styles.name}>
            {chunkName(index)}
            {segments.length > 0 && (
              <span className={styles.segCount}>{segments.length} 発話</span>
            )}
          </span>
          <span className={styles.time}>
            {formatShort(chunk.start, rate)} – {formatShort(chunk.end, rate)}
          </span>
        </div>
        {checked ? (
          <span className={styles.selectedLabel}>選択中</span>
        ) : recordingTail ? (
          <span className={styles.liveLabel}>録音中</span>
        ) : lockLabel ? (
          <span className={styles.lockLabel}>{lockLabel}</span>
        ) : (
          <Icon
            size={16}
            className={`${styles.state} ${styles[STATE_CLASS[chunk.state]] ?? ""}`}
            aria-label={info.label}
          />
        )}
      </div>
      {open && (
        <ul
          className={styles.segments}
          role="group"
          aria-label={`${chunkName(index)}の発話`}
        >
          {segments.map((segment) => (
            <li
              key={segment.id}
              role="treeitem"
              aria-level={2}
              aria-selected={segment.id === activeSegmentId}
            >
              <button
                type="button"
                tabIndex={-1}
                className={[
                  styles.segment,
                  segment.id === activeSegmentId ? styles.segmentActive : "",
                  segment.locked ? styles.segmentLocked : "",
                ]
                  .filter(Boolean)
                  .join(" ")}
                onClick={() => onJumpToSegment?.(segment.id)}
              >
                <span className={styles.segmentMeta}>
                  {formatShort(segment.start, rate)} ·{" "}
                  {segmentSpeaker(segment, names)}
                </span>
                <span className={styles.segmentText}>
                  {excerpt(segment.text) || "（本文なし）"}
                </span>
              </button>
            </li>
          ))}
          {showPartial && (
            <li className={styles.segmentPartial} role="none">
              <span className={styles.segmentMeta}>認識途中</span>
              <span className={styles.segmentText}>{partialText}</span>
            </li>
          )}
          {segments.length === 0 && !showPartial && (
            <li className={styles.segmentEmpty} role="none">
              {chunk.state === "recognized"
                ? "発話はありません（無音）"
                : "まだ発話はありません"}
            </li>
          )}
        </ul>
      )}
    </li>
  );
});
