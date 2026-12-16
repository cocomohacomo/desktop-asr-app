import type {
  ChunkState,
  CommandResult,
  Command,
  DocumentView,
  PartialView,
  RecognitionLock,
} from "@desktop-asr/contract";
import { PanelLeftClose, Search } from "lucide-react";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
} from "react";
import {
  chunkProgress,
  liveChunkId,
  partialTail,
  segmentsByChunk,
} from "../app/chunkFeedback.ts";
import {
  groupHeight,
  groupOffsets,
  groupWindow,
  VIRTUALIZE_CHUNKS_OVER,
} from "../app/chunkWindow.ts";
import { formatClock } from "../app/format.ts";
import { useShortcutHint } from "../app/shortcutHints.tsx";
import { Button } from "./Button.tsx";
import { ChunkLiveSummary } from "./ChunkLiveSummary.tsx";
import { ChunkRow, chunkRowId } from "./ChunkRow.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import { IconButton } from "./IconButton.tsx";
import styles from "./ChunkList.module.css";

type Filter = "all" | ChunkState;

const FILTER_LABEL: Record<Filter, string> = {
  all: "すべて",
  unrecognized: "未認識",
  recognizing: "認識中",
  recognized: "認識済み",
  error: "エラー",
};

export interface ChunkListProps {
  document: DocumentView | null;
  recognitionLocks: RecognitionLock[];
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
  /** 開け閉め・絞り込み・スクロールの覚え（ペインを閉じても残す, G6）。 */
  memory?: ChunkPaneMemory;
  /** 検索・履歴に切り替える（ヘッダーの検索と同じ, D-4）。 */
  onOpenSearch?: () => void;
}

/** 左ペインを閉じて開き直したときに戻す状態（MainEditor が持つ）。 */
export interface ChunkPaneMemory {
  manual: Map<string, boolean>;
  filter: Filter;
  focusIndex: number;
  scrollTop: number;
}

export function newChunkPaneMemory(): ChunkPaneMemory {
  return { manual: new Map(), filter: "all", focusIndex: 0, scrollTop: 0 };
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


/**
 * Left / チャンク・発話のリアルタイムフィードバック（APP-01 / APP-05）。
 * 上に今の認識（ChunkLiveSummary）、下にチャンクのツリー（ChunkRow）。
 * チャンクを開くと、その中の発話が流れて見える。発話を押すと本文のその発話へ移る。
 * チャンクが多いときは見える行だけ描く（R3）。
 */
export function ChunkList({
  document,
  recognitionLocks,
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
  memory,
  onOpenSearch,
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
  const partialText = partial?.text.trim() ? partialTail(partial.text) : null;

  const [focusIndex, setFocusIndexState] = useState(
    () => memory?.focusIndex ?? 0,
  );
  const [filter, setFilterState] = useState<Filter>(
    () => memory?.filter ?? "all",
  );
  /** 手で開け閉めしたチャンク（true 開く / false 閉じる）。無ければ自動（今のチャンク・今いる発話）。 */
  const [manual, setManualState] = useState<ReadonlyMap<string, boolean>>(
    () => new Map(memory?.manual ?? []),
  );
  const setFocusIndex = (next: number) => {
    setFocusIndexState(next);
    if (memory) memory.focusIndex = next;
  };
  const setFilter = (next: Filter) => {
    setFilterState(next);
    if (memory) memory.filter = next;
  };
  const setOpen = useCallback(
    (chunkId: string, open: boolean) =>
      setManualState((m) => {
        const next = new Map(m).set(chunkId, open);
        if (memory) memory.manual = next;
        return next;
      }),
    [memory],
  );
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [mergeError, setMergeError] = useState<string | null>(null);

  const isOpen = (chunkId: string) =>
    manual.get(chunkId) ?? (chunkId === live || activeChunkIds.has(chunkId));
  const visible = useMemo(
    () =>
      chunks
        .map((chunk, index) => ({ chunk, index }))
        .filter(({ chunk }) => filter === "all" || chunk.state === filter),
    [chunks, filter],
  );
  const segmentRows = (chunkId: string) =>
    (byChunk.get(chunkId)?.length ?? 0) +
    (chunkId === live && partialText ? 1 : 0);
  const offsets = groupOffsets(
    visible.map(({ chunk }) =>
      groupHeight(isOpen(chunk.id), segmentRows(chunk.id)),
    ),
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

  // スクロール位置（仮想化の範囲と、開き直したときの復元）。
  const listRef = useRef<HTMLOListElement>(null);
  const [scrollTop, setScrollTop] = useState(() => memory?.scrollTop ?? 0);
  const [viewport, setViewport] = useState(600);
  useEffect(() => {
    const el = listRef.current;
    if (!el) return;
    el.scrollTop = memory?.scrollTop ?? 0;
    const measure = () => setViewport(el.clientHeight || 600);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
    // 開いたときに 1 度だけ戻す。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const onScroll = () => {
    const top = listRef.current?.scrollTop ?? 0;
    setScrollTop(top);
    if (memory) memory.scrollTop = top;
  };
  /** 一覧の i 番目（visible の位置）が見えるようにスクロールする。 */
  const reveal = (visibleIndex: number) => {
    const el = listRef.current;
    if (!el || visibleIndex < 0) return;
    const top = offsets[visibleIndex] ?? 0;
    const rowBottom = top + groupHeight(false, 0);
    if (top < el.scrollTop) el.scrollTop = top;
    else if (rowBottom > el.scrollTop + el.clientHeight) {
      el.scrollTop = rowBottom - el.clientHeight;
    }
  };
  const visibleIndexOf = (chunkIndex: number) =>
    visible.findIndex(({ index }) => index === chunkIndex);

  // 今のチャンクが増えたら（録音・認識が進んだら）見えるところへ送る。
  useEffect(() => {
    if (!live) return;
    reveal(visible.findIndex(({ chunk }) => chunk.id === live));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [live]);

  const virtual = visible.length > VIRTUALIZE_CHUNKS_OVER;
  const range = virtual
    ? groupWindow(offsets, scrollTop, viewport)
    : { start: 0, end: visible.length };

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

  /** 見えている行の中で、今の行から delta だけ動いた行（チャンクの位置）。 */
  const step = (delta: number): number | null => {
    if (visible.length === 0) return null;
    const at = visibleIndexOf(focusIndex);
    const next =
      at < 0
        ? 0
        : Math.max(0, Math.min(visible.length - 1, at + delta));
    reveal(next);
    return visible[next]!.index;
  };

  const onListKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (chunks.length === 0) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const next = step(event.key === "ArrowDown" ? 1 : -1);
      if (next != null) setFocusIndex(next);
      return;
    }
    if (event.key === "Home" || event.key === "End") {
      event.preventDefault();
      const next = step(event.key === "Home" ? -visible.length : visible.length);
      if (next != null) setFocusIndex(next);
      return;
    }
    // 16.22.5 / 16.34.1: Shift+左右は Chunk 単位の選択拡張
    if (
      event.shiftKey &&
      (event.key === "ArrowRight" || event.key === "ArrowLeft")
    ) {
      event.preventDefault();
      const current = chunks[focusIndex];
      if (!current) return;
      const neighborIndex = step(event.key === "ArrowRight" ? 1 : -1);
      const neighbor = neighborIndex == null ? null : chunks[neighborIndex];
      if (!neighbor || neighborIndex == null) return;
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
      setOpen(current.id, event.key === "ArrowRight");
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

  const onRowClick = (index: number, chunkId: string, event: MouseEvent) => {
    setFocusIndex(index);
    setSelected((cur) => nextChunkSelection(cur, chunkId, event));
  };

  const focusedChunk = chunks[focusIndex];
  const liveState = recording ? "recording" : asrRunning ? "running" : "idle";

  return (
    <aside className={styles.pane} aria-label="チャンク・発話">
      <div className={styles.header}>
        <h2 className={styles.title}>チャンク・発話</h2>
        <span className={styles.headerActions}>
          {onOpenSearch && (
            <IconButton
              icon={Search}
              label="検索・履歴"
              onClick={onOpenSearch}
            />
          )}
          {onCollapse && (
            <IconButton
              icon={PanelLeftClose}
              label={closeHint}
              onClick={onCollapse}
            />
          )}
        </span>
      </div>
      <ChunkLiveSummary
        state={liveState}
        progress={progress}
        partialText={partialText}
        lastSegment={lastSegment}
        sampleRate={rate}
        onShowErrors={() => setFilter("error")}
        onJumpToSegment={onJumpToSegment}
      />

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
      {selected.size > 0 && (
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
      <ChunkLockBar locks={recognitionLocks} onCommand={onCommand} />
      <ol
        ref={listRef}
        className={styles.list}
        role="tree"
        aria-multiselectable="true"
        aria-label="チャンク"
        tabIndex={0}
        aria-activedescendant={
          focusedChunk && visibleIndexOf(focusIndex) >= range.start &&
          visibleIndexOf(focusIndex) < range.end
            ? chunkRowId(focusedChunk.id)
            : undefined
        }
        onKeyDown={onListKeyDown}
        onScroll={onScroll}
      >
        {chunks.length === 0 && (
          <li className={styles.empty} role="none">
            録音または音声の取り込みでチャンクができます。
          </li>
        )}
        {virtual && range.start > 0 && (
          <li
            className={styles.spacer}
            role="none"
            aria-hidden="true"
            style={{ height: offsets[range.start] }}
          />
        )}
        {visible.slice(range.start, range.end).map(({ chunk, index }) => (
          <ChunkRow
            key={chunk.id}
            chunk={chunk}
            index={index}
            segments={byChunk.get(chunk.id) ?? EMPTY}
            names={names}
            sampleRate={rate}
            open={isOpen(chunk.id)}
            focused={index === focusIndex}
            checked={selected.has(chunk.id)}
            isLive={chunk.id === live}
            recordingTail={recording && index === chunks.length - 1}
            lockLabel={chunkLockLabel(chunk, recognitionLocks)}
            partialText={chunk.id === live ? partialText : null}
            activeSegmentId={activeSegmentId}
            onRowClick={onRowClick}
            onToggleOpen={setOpen}
            onJumpToSegment={onJumpToSegment}
          />
        ))}
        {virtual && range.end < visible.length && (
          <li
            className={styles.spacer}
            role="none"
            aria-hidden="true"
            style={{
              height: offsets[visible.length]! - offsets[range.end]!,
            }}
          />
        )}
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

const EMPTY: readonly never[] = [];

/** 再認識のロックの帯（取消ボタン付き）。 */
function ChunkLockBar({
  locks,
  onCommand,
}: {
  locks: readonly RecognitionLock[];
  onCommand: (command: Command) => Promise<CommandResult>;
}) {
  if (locks.length === 0) return null;
  return (
    <div className={styles.lockBar}>
      {locks.map((lock) => (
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
  );
}
