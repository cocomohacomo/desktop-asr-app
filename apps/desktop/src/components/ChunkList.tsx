import type {
  CommandResult,
  ChunkState,
  Command,
  DocumentView,
  PartialView,
  RecognitionLock,
  RepresentativeSpeakerView,
  SegmentView,
} from "@desktop-asr/contract";
import {
  CircleAlert,
  CircleCheck,
  CircleDashed,
  ChevronDown,
  ChevronRight,
  LoaderCircle,
  PanelLeftClose,
  type LucideIcon,
} from "lucide-react";
import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import {
  chunkProgress,
  excerpt,
  liveChunkId,
  partialTail,
  segmentsByChunk,
} from "../app/chunkFeedback.ts";
import { formatClock, formatShort } from "../app/format.ts";
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import { IconButton } from "./IconButton.tsx";
import { useShortcutHint } from "../app/shortcutHints.tsx";
import styles from "./ChunkList.module.css";

export interface ChunkListProps {
  document: DocumentView | null;
  recognitionLocks: RecognitionLock[];
  compact?: boolean;
  readOnly?: boolean;
  onCommand: (command: Command) => Promise<CommandResult>;
  onCollapse?: () => void;
  /** 録音中（最後のチャンクが録音中のチャンク）。 */
  recording?: boolean;
  /** 認識が動いている。 */
  asrRunning?: boolean;
  /** 認識途中の本文（流れてくる Partial）。 */
  partial?: PartialView | null;
  /** 選んだチャンク（右の波形と共有する）。 */
  selected: ReadonlySet<string>;
  onSelectedChange: (next: Set<string>) => void;
  /** 本文で今いる発話（その発話のチャンクを開いて強調する）。 */
  activeSegmentId?: string | null;
  /** 発話を押したとき（本文のその発話へ移る）。 */
  onJumpToSegment?: (segmentId: string) => void;
}

/** クリックでのチャンクの選び方（Ctrl・⌘・Shift で足す・外す。同じ 1 件をもう一度押すと外す）。 */
export function nextChunkSelection(
  current: ReadonlySet<string>,
  chunkId: string,
  event: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean },
): Set<string> {
  if (event.ctrlKey || event.metaKey || event.shiftKey) {
    const next = new Set(current);
    if (next.has(chunkId)) next.delete(chunkId);
    else next.add(chunkId);
    return next;
  }
  return current.size === 1 && current.has(chunkId)
    ? new Set()
    : new Set([chunkId]);
}

/**
 * 再認識のロックでのチャンクの役割（pen.dev APP-05: 前・指定区間・後）。
 * 指定区間が優先。どのロックにも重ならなければ `null`。
 */
export function chunkLockLabel(
  chunk: { start: number; end: number },
  locks: readonly RecognitionLock[],
): string | null {
  const overlaps = (start: number, end: number) =>
    chunk.start < end && chunk.end > start;
  let label: string | null = null;
  for (const lock of locks) {
    const { before, target, after } = lock.window;
    if (overlaps(target.start, target.end)) return "指定区間・ロック";
    if (before.kind === "audio" && overlaps(before.start, before.end)) {
      label = "前・ロック";
    } else if (after.kind === "audio" && overlaps(after.start, after.end)) {
      label = "後・ロック";
    }
  }
  return label;
}

type Filter = "all" | ChunkState;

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

const FILTER_LABEL: Record<Filter, string> = {
  all: "すべて",
  unrecognized: "未認識",
  recognizing: "認識中",
  recognized: "認識済み",
  error: "エラー",
};

function chunkName(index: number): string {
  return `チャンク ${String(index + 1).padStart(2, "0")}`;
}

function speakerLabel(
  speaker: RepresentativeSpeakerView,
  names: Map<string, string>,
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

/** 選んだ Chunk が隣り合っているか。`indexOf` は Chunk ID → 位置（R28-1: 選択数×Chunk 数の探索をしない）。 */
export function areAdjacent(
  indexOf: ReadonlyMap<string, number>,
  selectedIds: Iterable<string>,
): boolean {
  const indices = [...new Set(selectedIds)]
    .map((id) => indexOf.get(id) ?? -1)
    .filter((i) => i >= 0)
    .sort((a, b) => a - b);
  if (indices.length < 2) return false;
  for (let i = 1; i < indices.length; i += 1) {
    if (indices[i] !== indices[i - 1]! + 1) return false;
  }
  return true;
}

function segmentSpeaker(
  segment: SegmentView,
  names: Map<string, string>,
): string {
  const ids = [...new Set(segment.speakerSpans.map((s) => s.speakerId))];
  if (ids.length === 0 || ids[0] == null) return "話者なし";
  if (ids.length > 1) return `複数（${ids.length}）`;
  return names.get(ids[0]) ?? "話者";
}

/**
 * Left / チャンク・発話のリアルタイムフィードバック（APP-01 / APP-05）。
 * 上に今の状態（録音・認識・進み・認識途中の本文・直近の確定）、下にチャンクの一覧。
 * チャンクを開くと、その中の発話が流れて見える。発話を押すと本文のその発話へ移る。
 */
export function ChunkList({
  document,
  recognitionLocks,
  compact = false,
  readOnly = false,
  onCommand,
  onCollapse,
  recording = false,
  asrRunning = false,
  partial = null,
  selected,
  onSelectedChange,
  activeSegmentId = null,
  onJumpToSegment,
}: ChunkListProps) {
  const closeHint = useShortcutHint("左ペインを閉じる", "toggleLeft");
  const rate = document?.audio?.sampleRate ?? 16_000;
  const chunks = document?.chunks ?? [];
  const segments = document?.segments ?? [];
  const speakers = document?.speakers ?? [];
  const names = useMemo(
    () =>
      new Map(speakers.map((speaker) => [speaker.id, speaker.name] as const)),
    [speakers],
  );
  const byChunk = useMemo(() => segmentsByChunk(segments), [segments]);
  const progress = useMemo(() => chunkProgress(chunks), [chunks]);
  const live = liveChunkId(chunks, recording);
  const activeChunkIds = useMemo(() => {
    const seg = segments.find((s) => s.id === activeSegmentId);
    return new Set(seg?.chunkIds ?? []);
  }, [segments, activeSegmentId]);
  const lastSegment = segments.at(-1) ?? null;

  const [focusIndex, setFocusIndex] = useState(0);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [mergeError, setMergeError] = useState<string | null>(null);
  const [filter, setFilter] = useState<Filter>("all");
  /** 手で開け閉めしたチャンク（true 開く / false 閉じる）。無ければ自動（今のチャンク・今いる発話）。 */
  const [manual, setManual] = useState<ReadonlyMap<string, boolean>>(
    () => new Map(),
  );
  const isOpen = (chunkId: string) =>
    manual.get(chunkId) ?? (chunkId === live || activeChunkIds.has(chunkId));
  const visible = useMemo(
    () =>
      chunks
        .map((chunk, index) => ({ chunk, index }))
        .filter(({ chunk }) => filter === "all" || chunk.state === filter),
    [chunks, filter],
  );
  const setSelected = (
    next: Set<string> | ((current: ReadonlySet<string>) => Set<string>),
  ) => onSelectedChange(typeof next === "function" ? next(selected) : next);
  const toggle = (chunkId: string) =>
    setSelected((current) =>
      nextChunkSelection(current, chunkId, {
        ctrlKey: true,
        metaKey: false,
        shiftKey: false,
      }),
    );

  const indexOf = useMemo(
    () => new Map(chunks.map((chunk, index) => [chunk.id, index] as const)),
    [chunks],
  );
  const canMerge = useMemo(
    () => areAdjacent(indexOf, selected),
    [indexOf, selected],
  );

  // 今のチャンクが増えたら（録音・認識が進んだら）見えるところへ送る。
  const listRef = useRef<HTMLOListElement>(null);
  useEffect(() => {
    if (!live) return;
    const el = listRef.current?.querySelector<HTMLElement>(
      `[data-chunk-id="${live}"]`,
    );
    el?.scrollIntoView?.({ block: "nearest" });
  }, [live]);

  const mergeSelected = async () => {
    if (!document || !canMerge) {
      setMergeError("隣り合うチャンクだけ結合できます。");
      return;
    }
    setMergeError(null);
    const result = await onCommand({
      type: "MergeChunks",
      baseDocRevision: document.docRevision,
      chunkIds: [...selected],
    });
    if (result.status === "rejected") {
      setMergeError(result.message);
      return;
    }
    setSelected(new Set());
  };

  const onListKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (compact || chunks.length === 0) return;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setFocusIndex((i) => Math.min(chunks.length - 1, i + 1));
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      setFocusIndex((i) => Math.max(0, i - 1));
    }
    // 16.22.5 / 16.34.1: Shift+左右は Chunk 単位の選択拡張
    if (
      event.shiftKey &&
      (event.key === "ArrowRight" || event.key === "ArrowLeft")
    ) {
      event.preventDefault();
      const current = chunks[focusIndex];
      if (!current) return;
      const neighborIndex =
        event.key === "ArrowRight"
          ? Math.min(chunks.length - 1, focusIndex + 1)
          : Math.max(0, focusIndex - 1);
      const neighbor = chunks[neighborIndex];
      if (!neighbor) return;
      setFocusIndex(neighborIndex);
      setSelected((prev) => {
        const next = new Set(prev);
        next.add(current.id);
        next.add(neighbor.id);
        return next;
      });
      return;
    }
    // 左右（Shift なし）でチャンクの発話を開け閉めする。
    if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
      const current = chunks[focusIndex];
      if (!current) return;
      event.preventDefault();
      setManual((m) => new Map(m).set(current.id, event.key === "ArrowRight"));
    }
    if (event.key === " " || event.key === "Enter") {
      const current = chunks[focusIndex];
      if (!current) return;
      if (event.key === " ") {
        event.preventDefault();
        toggle(current.id);
      }
      if (event.key === "Enter" && selected.size > 0) {
        event.preventDefault();
        setConfirmOpen(true);
      }
    }
    if (event.key.toLowerCase() === "m" && selected.size >= 2) {
      event.preventDefault();
      void mergeSelected();
    }
  };

  const liveState = recording ? "recording" : asrRunning ? "running" : "idle";
  const liveLabel = {
    recording: "録音中",
    running: "認識中",
    idle: "待機中",
  }[liveState];
  const partialText = partial?.text.trim() ? partialTail(partial.text) : null;

  return (
    <aside
      className={compact ? `${styles.pane} ${styles.compact}` : styles.pane}
      aria-label="チャンク・発話"
      tabIndex={0}
      onKeyDown={onListKeyDown}
    >
      <div className={styles.header}>
        <h2 className={styles.title}>チャンク・発話</h2>
        {onCollapse && (
          <IconButton
            icon={PanelLeftClose}
            label={closeHint}
            onClick={onCollapse}
          />
        )}
      </div>

      {!compact && (
        <section
          className={styles.live}
          aria-label="今の認識"
          aria-live="polite"
        >
          <div className={styles.liveHead}>
            <span className={`${styles.dot} ${styles[`dot_${liveState}`]}`} />
            <span className={styles.liveState}>{liveLabel}</span>
            <span className={styles.liveCount}>
              認識済み {progress.recognized} / {progress.total}
            </span>
          </div>
          <div
            className={styles.bar}
            role="progressbar"
            aria-label="認識済みのチャンク"
            aria-valuemin={0}
            aria-valuemax={progress.total}
            aria-valuenow={progress.recognized}
          >
            <span style={{ width: `${Math.round(progress.ratio * 100)}%` }} />
          </div>
          {(progress.recognizing > 0 || progress.error > 0) && (
            <div className={styles.liveChips}>
              {progress.recognizing > 0 && (
                <span className={styles.chipRunning}>
                  認識中 {progress.recognizing}
                </span>
              )}
              {progress.error > 0 && (
                <button
                  type="button"
                  className={styles.chipError}
                  onClick={() => setFilter("error")}
                >
                  エラー {progress.error}
                </button>
              )}
            </div>
          )}
          {partialText ? (
            <p className={styles.partial}>
              <span className={styles.partialLabel}>認識途中</span>
              {partialText}
            </p>
          ) : lastSegment ? (
            <button
              type="button"
              className={styles.lastFinal}
              onClick={() => onJumpToSegment?.(lastSegment.id)}
            >
              <span className={styles.partialLabel}>
                直近の確定 · {formatShort(lastSegment.start, rate)}
              </span>
              {excerpt(lastSegment.text, 48) || "（本文なし）"}
            </button>
          ) : (
            <p className={styles.partialEmpty}>
              録音か文字起こしを始めると、ここに認識の様子が流れます。
            </p>
          )}
        </section>
      )}

      {!compact && (
        <div className={styles.tools}>
          <div className={styles.summary}>
            <span>全 {chunks.length} チャンク</span>
            <select
              aria-label="状態で絞り込む"
              value={filter}
              onChange={(e) => setFilter(e.target.value as Filter)}
            >
              {(Object.keys(FILTER_LABEL) as Filter[]).map((key) => (
                <option key={key} value={key}>
                  {FILTER_LABEL[key]}
                </option>
              ))}
            </select>
          </div>
        </div>
      )}
      {!compact && selected.size > 0 && (
        <div className={styles.selectionBar}>
          <span>{selected.size} 件選択</span>
          <span className={styles.headerActions}>
            <Button
              disabled={readOnly || selected.size < 2 || !canMerge}
              title={
                readOnly
                  ? "読み取り専用です"
                  : canMerge
                    ? "隣り合うチャンクを結合"
                    : "隣り合うチャンクを 2 件以上選んでください"
              }
              onClick={() => void mergeSelected()}
            >
              結合
            </Button>
            <Button
              variant="primary"
              disabled={readOnly}
              title={readOnly ? "読み取り専用です" : undefined}
              onClick={() => setConfirmOpen(true)}
            >
              再認識
            </Button>
          </span>
        </div>
      )}
      {mergeError && <p className={styles.error}>{mergeError}</p>}
      {recognitionLocks.length > 0 && (
        <div className={styles.lockBar}>
          {recognitionLocks.map((lock) => (
            <div key={lock.jobId} className={styles.lockItem}>
              <span>
                {lock.state === "cancelling" ? "取消中" : "再認識中"} ·{" "}
                {lock.lockedSegmentIds.length} 区間
              </span>
              {lock.state === "running" && (
                <Button
                  onClick={() =>
                    void onCommand({ type: "CancelJob", jobId: lock.jobId })
                  }
                >
                  取消
                </Button>
              )}
            </div>
          ))}
        </div>
      )}
      <ol
        ref={listRef}
        className={styles.list}
        role="listbox"
        aria-multiselectable="true"
        aria-label="チャンク"
      >
        {chunks.length === 0 && (
          <li className={styles.empty}>
            録音または音声の取り込みでチャンクができます。
          </li>
        )}
        {visible.map(({ chunk, index }) => {
          const checked = selected.has(chunk.id);
          const focused = index === focusIndex;
          const info = STATE_INFO[chunk.state];
          const Icon = info.icon;
          const open = !compact && isOpen(chunk.id);
          const chunkSegments = byChunk.get(chunk.id) ?? [];
          const isLive = chunk.id === live;
          const Chevron = open ? ChevronDown : ChevronRight;
          return (
            <li
              key={chunk.id}
              data-chunk-id={chunk.id}
              className={styles.group}
              role="presentation"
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
                role="option"
                aria-selected={checked}
                aria-expanded={compact ? undefined : open}
                title={speakerLabel(chunk.representativeSpeaker, names)}
                onClick={(event) => {
                  setFocusIndex(index);
                  if (compact) return;
                  setSelected((cur) =>
                    nextChunkSelection(cur, chunk.id, event),
                  );
                }}
              >
                {!compact && (
                  <button
                    type="button"
                    className={styles.expand}
                    aria-label={open ? "発話を閉じる" : "発話を開く"}
                    tabIndex={-1}
                    onClick={(event) => {
                      event.stopPropagation();
                      setManual((m) => new Map(m).set(chunk.id, !open));
                    }}
                  >
                    <Chevron size={14} aria-hidden="true" />
                  </button>
                )}
                <div className={styles.meta}>
                  <span className={styles.name}>
                    {chunkName(index)}
                    {chunkSegments.length > 0 && (
                      <span className={styles.segCount}>
                        {chunkSegments.length} 発話
                      </span>
                    )}
                  </span>
                  <span className={styles.time}>
                    {formatShort(chunk.start, rate)} –{" "}
                    {formatShort(chunk.end, rate)}
                  </span>
                </div>
                {checked ? (
                  <span className={styles.selectedLabel}>選択中</span>
                ) : recording && index === chunks.length - 1 ? (
                  <span className={styles.liveLabel}>録音中</span>
                ) : chunkLockLabel(chunk, recognitionLocks) ? (
                  <span className={styles.lockLabel}>
                    {chunkLockLabel(chunk, recognitionLocks)}
                  </span>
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
                  aria-label={`${chunkName(index)}の発話`}
                >
                  {chunkSegments.map((segment) => (
                    <li key={segment.id}>
                      <button
                        type="button"
                        className={[
                          styles.segment,
                          segment.id === activeSegmentId
                            ? styles.segmentActive
                            : "",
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
                  {isLive && partialText && (
                    <li className={styles.segmentPartial}>
                      <span className={styles.segmentMeta}>認識途中</span>
                      <span className={styles.segmentText}>{partialText}</span>
                    </li>
                  )}
                  {chunkSegments.length === 0 && !(isLive && partialText) && (
                    <li className={styles.segmentEmpty}>
                      {chunk.state === "recognized"
                        ? "発話はありません（無音）"
                        : "まだ発話はありません"}
                    </li>
                  )}
                </ul>
              )}
            </li>
          );
        })}
      </ol>
      <div className={styles.footer}>
        <span>音声全体</span>
        <span className={styles.total}>
          {document?.audio
            ? formatClock(document.audio.totalSamples, rate)
            : "—"}
        </span>
      </div>

      {confirmOpen && (
        <ConfirmDialog
          title="選択したチャンクを再認識します"
          body={
            `対象チャンク: ${selected.size} 件。\n` +
            "関連する区間は処理中ロックされ、完了まで編集できません。\n" +
            "音声原本は変更されず、認識結果だけが更新されます。"
          }
          confirmLabel="再認識を開始"
          onCancel={() => setConfirmOpen(false)}
          onConfirm={() => {
            setConfirmOpen(false);
            void onCommand({
              type: "RequestReRecognition",
              chunkIds: [...selected],
            });
            setSelected(new Set());
          }}
        />
      )}
    </aside>
  );
}
