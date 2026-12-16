import type {
  Command,
  CommandResult,
  DocumentView,
} from "@desktop-asr/contract";
import {
  ChevronDown,
  ChevronRight,
  Headphones,
  ListChecks,
} from "lucide-react";
import { useMemo, useState } from "react";
import { excerpt } from "../app/chunkFeedback.ts";
import { speakerGroups } from "../app/editAssist.ts";
import { formatShort } from "../app/format.ts";
import { IconButton } from "./IconButton.tsx";
import styles from "./EditAssistPane.module.css";

export interface SpeakerViewProps {
  document: DocumentView | null;
  activeSegmentId: string | null;
  selected: ReadonlySet<string>;
  onSelect: (segmentIds: Set<string>) => void;
  onJumpToSegment: (segmentId: string) => void;
  onCommand: (command: Command) => Promise<CommandResult>;
  /** 開け閉めの覚え（ペインを閉じても残す）。 */
  open: Map<string, boolean>;
  onOpenChange: (key: string, open: boolean) => void;
}

const UNASSIGNED = "__unassigned";

function duration(samples: number, rate: number): string {
  const seconds = Math.round(samples / rate);
  const m = Math.floor(seconds / 60);
  const s = seconds % 60;
  return m > 0 ? `${m}分${String(s).padStart(2, "0")}秒` : `${s}秒`;
}

/**
 * 話者別の表示（話者ごとの発話・話した長さ）。発話を押すと本文へ移る。
 * 話者ごとに「すべて選ぶ」（一括で話者を変える・結合する）と「最初の発話を試聴」。
 */
export function SpeakerView({
  document,
  activeSegmentId,
  selected,
  onSelect,
  onJumpToSegment,
  onCommand,
  open,
  onOpenChange,
}: SpeakerViewProps) {
  const rate = document?.audio?.sampleRate ?? 16_000;
  const segments = document?.segments ?? [];
  const groups = useMemo(
    () => speakerGroups(segments, document?.speakers ?? []),
    [segments, document?.speakers],
  );
  const byId = useMemo(
    () => new Map(segments.map((s) => [s.id, s] as const)),
    [segments],
  );
  const totalSamples = groups.reduce((a, g) => a + g.samples, 0) || 1;
  const [showAll, setShowAll] = useState<ReadonlySet<string>>(new Set());

  if (segments.length === 0 && groups.length === 0) {
    return (
      <p className={styles.empty}>
        文字起こしすると、話者ごとの発話がここに並びます。
      </p>
    );
  }

  const audition = async (segmentId: string) => {
    const result = await onCommand({ type: "SetLoopSegment", segmentId });
    if (result.status === "rejected") return;
    await onCommand({ type: "SetPlaybackMode", mode: "segmentLoop" });
  };

  return (
    <ul className={styles.groupList} aria-label="話者別">
      {groups.map((group) => {
        const key = group.id ?? UNASSIGNED;
        const hasActive =
          activeSegmentId != null && group.segmentIds.includes(activeSegmentId);
        const isOpen = open.get(key) ?? hasActive;
        const Chevron = isOpen ? ChevronDown : ChevronRight;
        const allSelected =
          group.segmentIds.length > 0 &&
          group.segmentIds.every((id) => selected.has(id));
        const limit = showAll.has(key) ? Infinity : 30;
        const first = group.segmentIds.find((id) => !byId.get(id)?.locked);
        return (
          <li key={key} className={styles.group}>
            <div className={styles.groupHead}>
              <button
                type="button"
                className={styles.groupToggle}
                aria-expanded={isOpen}
                onClick={() => onOpenChange(key, !isOpen)}
              >
                <Chevron size={14} aria-hidden="true" />
                <span
                  className={`${styles.speakerDot} ${group.id ? "" : styles.speakerDotNone}`}
                  aria-hidden="true"
                />
                <span className={styles.groupName}>{group.name}</span>
                {group.role && (
                  <span className={styles.role}>{group.role}</span>
                )}
                <span className={styles.groupMeta}>
                  {group.segmentIds.length} 発話 ·{" "}
                  {duration(group.samples, rate)}
                </span>
              </button>
              <IconButton
                icon={ListChecks}
                label={
                  allSelected
                    ? `${group.name}の発話の選択を解除`
                    : `${group.name}の発話をすべて選ぶ`
                }
                pressed={allSelected}
                disabled={group.segmentIds.length === 0}
                onClick={() =>
                  onSelect(allSelected ? new Set() : new Set(group.segmentIds))
                }
              />
              <IconButton
                icon={Headphones}
                label={`${group.name}の最初の発話を試聴`}
                disabled={!first || !document?.audio}
                onClick={() => first && void audition(first)}
              />
            </div>
            <div
              className={styles.share}
              aria-hidden="true"
              title={`${Math.round((group.samples / totalSamples) * 100)}%`}
            >
              <span
                style={{ width: `${(group.samples / totalSamples) * 100}%` }}
              />
            </div>
            {isOpen && (
              <ul className={styles.items} aria-label={`${group.name}の発話`}>
                {group.segmentIds.slice(0, limit).map((id) => {
                  const segment = byId.get(id);
                  if (!segment) return null;
                  return (
                    <li key={id}>
                      <button
                        type="button"
                        className={[
                          styles.item,
                          id === activeSegmentId ? styles.itemActive : "",
                          selected.has(id) ? styles.itemSelected : "",
                        ]
                          .filter(Boolean)
                          .join(" ")}
                        onClick={(event) => {
                          if (event.ctrlKey || event.metaKey || event.shiftKey) {
                            const next = new Set(selected);
                            if (next.has(id)) next.delete(id);
                            else next.add(id);
                            onSelect(next);
                            return;
                          }
                          onJumpToSegment(id);
                        }}
                      >
                        <span className={styles.itemMeta}>
                          {formatShort(segment.start, rate)}
                        </span>
                        <span className={styles.itemText}>
                          {excerpt(segment.text) || "（本文なし）"}
                        </span>
                      </button>
                    </li>
                  );
                })}
                {group.segmentIds.length > limit && (
                  <li>
                    <button
                      type="button"
                      className={styles.more}
                      onClick={() =>
                        setShowAll((s) => new Set(s).add(key))
                      }
                    >
                      残り {group.segmentIds.length - limit} 件を表示
                    </button>
                  </li>
                )}
                {group.segmentIds.length === 0 && (
                  <li className={styles.itemEmpty}>発話はありません</li>
                )}
              </ul>
            )}
          </li>
        );
      })}
    </ul>
  );
}
