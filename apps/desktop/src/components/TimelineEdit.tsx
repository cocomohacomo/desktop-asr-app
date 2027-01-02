import type { ChunkEdge, DocumentView, RecognitionLock, SampleSpan } from "@desktop-asr/contract";
import {
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
} from "react";
import {
  comboFromEvent,
  CURSOR_FINE,
  CURSOR_STEP,
  shortcutActionOf,
  type ShortcutAction,
  type TimelineAction,
} from "../app/keyboardShortcuts.ts";
import { BOUNDARY_FINE_MS, CURSOR_FINE_MS, CURSOR_STEP_MS } from "../app/limits.ts";
import { ShortcutBindingsContext } from "../app/shortcutHints.tsx";
import {
  boundaryKeyOf,
  caretRange,
  edgesOf,
  gripOf,
  gripRange,
  movedCaret,
  nextGap,
  nextPoint,
  spanAt,
  type EditMode,
  type Grip,
  type TimelineCaret,
} from "../app/timelineEdit.ts";
import { emptyGaps } from "../app/newChunk.ts";
import {
  adjacentBoundary,
  boundaryKeyAction,
  formatDelta,
  formatPrecise,
  timelineBoundaries,
  type BoundaryKeyAction,
} from "../app/timelineView.ts";
import { keptSpan } from "../app/trim.ts";
import { tr } from "../i18n.ts";
import styles from "./TimelineEdit.module.css";

/** タイムライン編集で操作の対象になる所。範囲を選んでいればその範囲、無ければカーソルのあるチャンク。 */
export interface TimelineSelection extends SampleSpan {
  /** 範囲を選んでいる。 */
  ranged: boolean;
  /** 掛かっている発話（文書順）。 */
  segmentIds: string[];
  chunkIds: string[];
}

type Direction = -1 | 1;
/** 動かし方: 秒数、発話・チャンクの境目、チャンク 1 つ分、音声の端、カーソルのある発話の端、1 画面分。 */
type Move = "step" | "fine" | "segment" | "chunk" | "whole" | "end" | "line" | "page";

const MOVES: Partial<Record<TimelineAction, readonly [Move, Direction, boolean]>> = {
  timelinePrev: ["step", -1, false],
  timelineNext: ["step", 1, false],
  timelinePrevFine: ["fine", -1, false],
  timelineNextFine: ["fine", 1, false],
  timelinePrevSegment: ["segment", -1, false],
  timelineNextSegment: ["segment", 1, false],
  timelinePrevChunk: ["chunk", -1, false],
  timelineNextChunk: ["chunk", 1, false],
  timelineFirst: ["end", -1, false],
  timelineLast: ["end", 1, false],
  timelineExtendPrev: ["step", -1, true],
  timelineExtendNext: ["step", 1, true],
  timelineExtendPrevFine: ["fine", -1, true],
  timelineExtendNextFine: ["fine", 1, true],
  timelineExtendPrevSegment: ["segment", -1, true],
  timelineExtendNextSegment: ["segment", 1, true],
  timelineExtendPrevChunk: ["chunk", -1, true],
  timelineExtendNextChunk: ["chunk", 1, true],
  timelineExtendPrevWhole: ["whole", -1, true],
  timelineExtendNextWhole: ["whole", 1, true],
  timelineExtendFirst: ["end", -1, true],
  timelineExtendLast: ["end", 1, true],
  timelineSegmentStart: ["line", -1, false],
  timelineSegmentEnd: ["line", 1, false],
  timelinePrevPage: ["page", -1, false],
  timelineNextPage: ["page", 1, false],
  timelineExtendSegmentStart: ["line", -1, true],
  timelineExtendSegmentEnd: ["line", 1, true],
  timelineExtendPrevPage: ["page", -1, true],
  timelineExtendNextPage: ["page", 1, true],
};

export interface TimelineEditOptions {
  mode: EditMode;
  document: DocumentView | null;
  rate: number;
  total: number;
  readOnly: boolean;
  locks: readonly RecognitionLock[];
  /** 見える所へスクロールする。 */
  reveal: (from: number, to: number) => void;
  onMode: (mode: EditMode) => void;
  /** 対象が変わった。 */
  onSelect: (selection: TimelineSelection) => void;
  onMoveEdge: (chunkId: string, edge: ChunkEdge, to: number) => Promise<string | null>;
  onMoveInner: (segmentId: string, to: number) => Promise<string | null>;
  /** 本文へ戻る。`segmentId` があれば、その先頭へ。 */
  onExit: (segmentId: string | null) => void;
  onMerge: (selection: TimelineSelection) => void;
  onClear: (span: SampleSpan) => void;
  onCopy: (selection: TimelineSelection) => void;
  /** 範囲を 1 つのチャンクに切り出し、認識して本文に入れる。始められたら true。 */
  onRecognize: (span: SampleSpan) => boolean;
  /** カーソルの所で、発話とチャンクを分ける。 */
  onSplit: (at: number) => Promise<string | null>;
  /** カーソルのある、文字の無い所を認識する。 */
  onCreateAt: (at: number) => void;
  /** 見えている長さ。 */
  page: () => number;
  /** 鳴らしている位置。止まっていれば null。 */
  playhead: () => number | null;
  onProblem: (message: string | null) => void;
}

/** タイムライン編集モード: カーソルを動かす・範囲を選ぶ・端を動かす・キー。 */
export function useTimelineEdit(options: TimelineEditOptions) {
  const { mode, document, rate, total, readOnly, locks, onProblem } = options;
  const bindings = useContext(ShortcutBindingsContext);
  const chunks = useMemo(() => document?.chunks ?? [], [document?.chunks]);
  const segments = useMemo(() => document?.segments ?? [], [document?.segments]);
  const kept = document && keptSpan(document);
  const from = kept?.start ?? 0;
  const until = Math.max(from, kept?.end ?? total);
  const boundaries = useMemo(() => timelineBoundaries(chunks, segments), [chunks, segments]);
  // 文字を消したチャンクは、カーソルの止まる所にしない。
  const written = useMemo(
    () => chunks.filter((c) => segments.some((s) => s.start < c.end && c.start < s.end)),
    [chunks, segments],
  );
  const points = useMemo(
    () => ({ segment: edgesOf(segments), chunk: edgesOf(written) }),
    [segments, written],
  );

  const [placed, setCaret] = useState<TimelineCaret>({ at: 0, anchor: null });
  // キーは描き直しより速く続くことがあるので、今の値は ref に持つ。
  const caretRef = useRef(placed);
  const place = (next: TimelineCaret) => {
    caretRef.current = next;
    setCaret(next);
  };
  const [grip, setGrip] = useState<Grip | null>(null);
  /** つかんだ端の仮の位置。動かしていなければ null。 */
  const [to, setTo] = useState<number | null>(null);
  /** モードに入ったときの位置（動かさずに戻れば、本文の元のカーソルへ戻す）。 */
  const entered = useRef<number | null>(null);
  const cursorRef = useRef<HTMLDivElement>(null);
  const active = mode === "timeline";

  const inside = (at: number) => Math.round(Math.min(until, Math.max(from, at)));
  const gaps = () => emptyGaps(segments, { start: from, end: until }, rate);
  const over = <T extends SampleSpan & { id: string }>(spans: readonly T[], span: SampleSpan) =>
    spans.filter((s) => s.start < span.end && span.start < s.end).map((s) => s.id);
  const selectionOf = (caret = caretRef.current): TimelineSelection => {
    const range = caretRange(caret);
    const span = range ?? spanAt(written, caret.at) ?? { start: caret.at, end: caret.at };
    return {
      start: span.start,
      end: span.end,
      ranged: range !== null,
      segmentIds: over(segments, span),
      chunkIds: over(chunks, span),
    };
  };

  const focusCursor = () => cursorRef.current?.focus({ preventScroll: true });
  /** つかむ・離す・動かすたびに増える。境界の移動を待つ間に次の操作を始めたかを見分ける。 */
  const turn = useRef(0);
  const release = () => {
    turn.current += 1;
    setGrip(null);
    setTo(null);
  };
  /** カーソルを `at` へ動かす（`extend` なら範囲を選ぶ）。 */
  const moveTo = (at: number, extend = false) => {
    release();
    onProblem(null);
    const next = movedCaret(caretRef.current, inside(at), extend);
    place(next);
    options.reveal(next.at, next.at);
  };
  /** 範囲を選ぶ（カーソルは終わり）。 */
  const select = (span: SampleSpan) => {
    release();
    onProblem(null);
    place({ anchor: inside(span.start), at: inside(span.end) });
    options.reveal(span.start, span.end);
  };
  /** `at` のチャンク（無ければ、文字の無い所）を範囲で選ぶ。 */
  const selectAt = (at: number) => {
    const span = spanAt(written, at) ?? gaps().find((g) => g.start <= at && at <= g.end);
    if (span) select(span);
  };

  /** タイムライン編集に入り、カーソルを `at` に置く。 */
  const enter = (at: number) => {
    if (until <= from) {
      onProblem(tr("timelineEdit.nothing"));
      return false;
    }
    moveTo(at);
    if (!active) entered.current = caretRef.current.at;
    options.onMode("timeline");
    return true;
  };
  const latest = useRef({ focusCursor, options });
  latest.current = { focusCursor, options };
  useLayoutEffect(() => {
    if (active) latest.current.focusCursor();
    else {
      caretRef.current = { ...caretRef.current, anchor: null };
      setCaret(caretRef.current);
      setGrip(null);
      setTo(null);
    }
  }, [active]);
  // 対象（カーソルのあるチャンク・選んだ範囲）が変わった・作り直されたら知らせる。
  const target = active ? selectionOf(placed) : null;
  const signature = target && [target.ranged, target.start, target.end, ...target.segmentIds].join();
  const told = useRef<string | null>(null);
  useEffect(() => {
    if (signature !== null && target && told.current !== signature) options.onSelect(target);
    told.current = signature;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [signature]);
  // 音声が無くなったら本文へ戻す。短くなったら、カーソルを中に入れる。
  const empty = active && until <= from;
  useEffect(() => {
    if (empty) latest.current.options.onExit(null);
  }, [empty]);
  useEffect(() => {
    const { at, anchor } = caretRef.current;
    const clamp = (n: number) => Math.min(until, Math.max(from, n));
    if (clamp(at) !== at || (anchor !== null && clamp(anchor) !== anchor)) {
      place({ at: clamp(at), anchor: anchor === null ? null : clamp(anchor) });
    }
  }, [from, until]);

  const range = grip && gripRange(grip, { chunks, segments }, boundaries, rate, total);
  const lost = grip !== null && range === null;
  useEffect(() => {
    if (!lost) return;
    setGrip(null);
    setTo(null);
  }, [lost]);

  /** 端を動かせない理由。 */
  const blocked = (own: { min: number; max: number }) => {
    if (readOnly) return tr("common.isReadOnly");
    const locked = locks.some((lock) => {
      const { before, target: middle, after } = lock.window;
      return [middle, before, after].some((w) => "start" in w && w.start < own.max && w.end > own.min);
    });
    return locked ? tr("timeline.lockReason2") : null;
  };
  const hold = (next: Grip) => {
    const own = gripRange(next, { chunks, segments }, boundaries, rate, total);
    if (!own) return onProblem(tr("timeline.lockReason"));
    onProblem(blocked(own));
    turn.current += 1;
    place({ at: own.at, anchor: null });
    setGrip(next);
    setTo(null);
    options.reveal(own.at, own.at);
  };
  const nudge = (position: number) => {
    if (!range) return;
    const reason = blocked(range);
    onProblem(reason);
    if (reason) return;
    const next = Math.round(Math.min(range.max, Math.max(range.min, position)));
    turn.current += 1;
    setTo(next);
    options.reveal(next, next);
  };
  const commit = async (own: Grip | null = grip, position = to, at = range?.at) => {
    if (!own || position === null || position === at) return release();
    onProblem(null);
    const started = turn.current;
    const problem =
      own.kind === "edge"
        ? await options.onMoveEdge(own.chunkId, own.edge, position)
        : await options.onMoveInner(own.segmentId, position);
    if (problem) onProblem(problem);
    else if (turn.current === started) {
      place({ at: inside(position), anchor: null });
      release();
    }
  };
  const samples = (ms: number) => Math.round((rate * ms) / 1000);

  const runBoundary = (action: BoundaryKeyAction, repeat: boolean) => {
    if (!grip || !range) return;
    if (action.type === "move") {
      const step = samples(action.fine ? CURSOR_FINE_MS : CURSOR_STEP_MS);
      nudge((to ?? range.at) + action.direction * step);
    } else if (action.type === "go") {
      const key = adjacentBoundary(
        boundaries,
        boundaryKeyOf(grip, chunks),
        range.at,
        action.direction,
        action.chunkOnly ? "chunk" : undefined,
      );
      const found = boundaries.find((b) => b.key === key);
      if (found) hold(gripOf(found));
    } else if (action.type === "commit") {
      // 押し続けても、結果を待つ間に同じ移動を重ねて送らない。
      if (!repeat) void commit();
    } else if (to !== null) {
      setTo(null);
      onProblem(null);
    } else release();
  };

  const exit = () => {
    const { at } = caretRef.current;
    const near = spanAt(segments, at) ?? segments.find((s) => s.start >= at) ?? segments.at(-1);
    release();
    onProblem(null);
    options.onExit(at === entered.current ? null : (near?.id ?? null));
  };
  const moved = (how: Move, direction: Direction): number => {
    const { at } = caretRef.current;
    const span = { start: from, end: until };
    switch (how) {
      case "step":
        return at + direction * samples(CURSOR_STEP_MS);
      case "fine":
        return at + direction * samples(CURSOR_FINE_MS);
      case "segment":
        return nextPoint(points.segment, at, direction, span);
      case "chunk":
        return nextPoint(points.chunk, at, direction, span);
      case "whole":
        return nextPoint(written.map((c) => (direction < 0 ? c.start : c.end)), at, direction, span);
      case "end":
        return direction < 0 ? from : until;
      case "page":
        return at + direction * options.page();
      case "line": {
        const own = spanAt(segments, at) ?? spanAt(gaps(), at);
        return own ? (direction < 0 ? own.start : own.end) : at;
      }
    }
  };
  const run = (action: TimelineAction) => {
    const move = MOVES[action];
    if (move) {
      const [how, direction, extend] = move;
      const heard = extend && caretRef.current.anchor === null ? options.playhead() : null;
      // 聞きながら選ぶ: 1 回目は、カーソルから今鳴っている所まで。
      if (heard !== null && inside(heard) !== caretRef.current.at && (how === "step" || how === "fine")) return moveTo(heard, true);
      return moveTo(moved(how, direction), extend);
    }
    const selection = selectionOf();
    const { start, end, ranged, chunkIds } = selection;
    switch (action) {
      case "timelinePrevGap":
      case "timelineNextGap": {
        const own = ranged ? { start, end } : null;
        const gap = nextGap(gaps(), caretRef.current.at, own, action === "timelinePrevGap" ? -1 : 1);
        return gap ? select(gap) : onProblem(tr("timelineNewChunk.noGap"));
      }
      case "timelineOpen":
        onProblem(null);
        if (!ranged) {
          const { at } = caretRef.current;
          const silent = !segments.some((s) => s.start <= at && at <= s.end);
          // 発話の間の、文字起こしできる長さのある所。
          if (silent && spanAt(gaps(), at)) return options.onCreateAt(at);
          void options.onSplit(at).then((problem) => problem && onProblem(problem));
          return;
        }
        // 本文で文字を打つと選択が置き換わるように、カーソルを範囲の終わりへ移し、次を選べるようにする。
        if (options.onRecognize({ start, end })) moveTo(end);
        return;
      case "timelineMerge":
        if (chunkIds.length < 2) return onProblem(tr("timelineEdit.mergeNeedsTwo"));
        return options.onMerge(selection);
      case "timelineClear":
      case "timelineJoinPrev": {
        if (ranged) return options.onClear({ start, end });
        const index = written.findIndex((c) => c.id === spanAt(written, caretRef.current.at)?.id);
        const pair = action === "timelineClear" ? [written[index], written[index + 1]] : [written[index - 1], written[index]];
        const [before, after] = pair;
        if (index < 0 || !before || !after) return onProblem(tr("timelineEdit.joinNone"));
        const span = { start: before.start, end: after.end };
        return options.onMerge({
          ...span,
          ranged: false,
          segmentIds: over(segments, span),
          chunkIds: [before.id, after.id],
        });
      }
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    const combo = comboFromEvent(event.nativeEvent);
    const take = () => {
      event.preventDefault();
      event.stopPropagation();
    };
    if (combo === "Ctrl+A") {
      take();
      select({ start: from, end: until });
      return;
    }
    if (combo === "Ctrl+C") {
      take();
      const selection = selectionOf();
      if (selection.segmentIds.length > 0) options.onCopy(selection);
      return;
    }
    if (grip) {
      const action = boundaryKeyAction(event.nativeEvent, bindings);
      if (action) {
        take();
        runBoundary(action, event.repeat);
      }
      return;
    }
    if (combo === "Escape") {
      take();
      // 本文と同じく、まず選択を外す。
      if (caretRef.current.anchor !== null) place({ ...caretRef.current, anchor: null });
      else exit();
      return;
    }
    const action = shortcutActionOf(combo, bindings, ["timeline"]);
    if (action === "none") return;
    take();
    if (!event.repeat || MOVES[action as TimelineAction]) run(action as TimelineAction);
  };

  /** 端のドラッグ。選んだ範囲の端はその場で、チャンクの端は離した所で決める。 */
  const dragged = useRef<{ edge: Grip; at: number; to: number; range: { min: number; max: number } } | null>(null);
  const dragProps = (edge: ChunkEdge, sampleAt: (clientY: number) => number) => ({
    onPointerDown: (event: PointerEvent<HTMLElement>) => {
      event.stopPropagation();
      if (event.button !== 0) return;
      event.preventDefault();
      focusCursor();
      const chosen = caretRange(caretRef.current);
      if (chosen) {
        // 引いた端がカーソルになるように、起点を反対の端にする。
        const [anchor, at] = edge === "start" ? [chosen.end, chosen.start] : [chosen.start, chosen.end];
        place({ anchor, at });
        event.currentTarget.setPointerCapture(event.pointerId);
        return;
      }
      const chunk = spanAt(written, caretRef.current.at);
      if (!chunk) return;
      const next: Grip = { kind: "edge", chunkId: chunk.id, edge };
      const own = gripRange(next, { chunks, segments }, boundaries, rate, total);
      hold(next);
      if (!own || blocked(own)) return;
      dragged.current = { edge: next, at: own.at, to: own.at, range: own };
      event.currentTarget.setPointerCapture(event.pointerId);
    },
    onPointerMove: (event: PointerEvent<HTMLElement>) => {
      if (!event.currentTarget.hasPointerCapture(event.pointerId)) return;
      const at = sampleAt(event.clientY);
      const now = dragged.current;
      if (!now) return place(movedCaret(caretRef.current, inside(at), true));
      now.to = Math.round(Math.min(now.range.max, Math.max(now.range.min, at)));
      setTo(now.to);
    },
    onPointerUp: () => {
      const now = dragged.current;
      dragged.current = null;
      // 動かさずに離したら、つかんだままにする（キーで動かせる）。
      if (now && now.to !== now.at) void commit(now.edge, now.to, now.at);
    },
    onPointerCancel: () => {
      dragged.current = null;
      setTo(null);
    },
  });

  return {
    active: active && !empty,
    cursorRef,
    /** カーソルの位置。 */
    at: range ? (to ?? range.at) : placed.at,
    grip: range && { moved: to !== null ? to - range.at : 0 },
    selection: target,
    selectionNow: () => selectionOf(),
    atNow: () => caretRef.current.at,
    onKeyDown,
    dragProps,
    enter,
    exit,
    focusCursor,
    moveTo,
    select,
    selectAt,
    /** 前後のチャンクの始まりへ移り、そのチャンクを返す。 */
    step: (direction: Direction): TimelineSelection | null => {
      const { at } = caretRef.current;
      const own = spanAt(written, at);
      const chunk =
        direction < 0
          ? written.findLast((c) => c.start < (own?.start ?? at))
          : written.find((c) => c.start > (own?.start ?? at));
      if (!chunk) return null;
      moveTo(chunk.start);
      return selectionOf();
    },
    /** `near` にいちばん近い、チャンクの端をつかむ。 */
    holdNearest: (near: number) => {
      if (!active && !enter(near)) return;
      const { at } = caretRef.current;
      const away = (c: SampleSpan) => Math.max(c.start - at, at - c.end, 0);
      const chunk =
        spanAt(written, at) ?? written.toSorted((a, b) => away(a) - away(b))[0];
      if (!chunk) return onProblem(tr("timeline.lockReason"));
      hold({
        kind: "edge",
        chunkId: chunk.id,
        edge: Math.abs(chunk.end - at) <= Math.abs(at - chunk.start) ? "end" : "start",
      });
    },
  };
}

export type TimelineEditControl = ReturnType<typeof useTimelineEdit>;

/** 選んだ範囲と、編集する位置を示すカーソル。カーソルのあるチャンクは、帯の強調だけで示す。 */
export function TimelineCursor({
  control,
  rate,
  total,
  toY,
  sampleAt,
}: {
  control: TimelineEditControl;
  rate: number;
  total: number;
  toY: (samples: number) => number;
  sampleAt: (clientY: number) => number;
}) {
  const { active, at, grip, selection } = control;
  if (!active || !selection) return null;
  const top = toY(selection.start);
  const { ranged } = selection;
  const sized = selection.end > selection.start;
  return (
    <>
      {sized && ranged && (
        <div
          className={styles.range}
          style={{ top, height: Math.max(2, toY(selection.end) - top) }}
          data-timeline-selection="range"
          aria-hidden="true"
        />
      )}
      {/* チャンクの端は、つかんでいるとき（Alt+B）だけ引ける。範囲を引き始めたつもりで動かさないように。 */}
      {sized &&
        (ranged || grip) &&
        (["start", "end"] as const).map((edge) => (
          <div
            key={edge}
            className={styles.edge}
            style={{ top: toY(selection[edge]) }}
            data-timeline-edge={edge}
            title={ranged ? tr("timelineEdit.dragRange") : tr("timelineEdit.dragEdge")}
            onClick={(event) => event.stopPropagation()}
            onDoubleClick={(event) => event.stopPropagation()}
            {...control.dragProps(edge, sampleAt)}
          />
        ))}
      <div
        ref={control.cursorRef}
        className={[styles.cursor, grip ? styles.held : ""].filter(Boolean).join(" ")}
        style={{ top: toY(at) }}
        role="slider"
        tabIndex={0}
        data-timeline-cursor={grip ? "edge" : ranged ? "range" : "caret"}
        aria-label={grip ? tr("timelineEdit.edgeOf") : tr("timelineEdit.cursor")}
        aria-orientation="vertical"
        aria-valuemin={0}
        aria-valuemax={Math.round(total)}
        aria-valuenow={Math.round(at)}
        aria-valuetext={formatPrecise(at, rate)}
        onKeyDown={control.onKeyDown}
      >
        {/* 位置が変わるたびに点滅を始めから（動かした直後は「▶」が点いている）。 */}
        <span key={Math.round(at)} className={styles.line} />
        <span className={styles.time}>
          {formatPrecise(at, rate)}
          {grip && grip.moved !== 0 && (
            <>
              <br />
              {formatDelta(grip.moved, rate)}
            </>
          )}
        </span>
      </div>
    </>
  );
}

/** 案内の 1 行。キーは今の割り当てを出す（割り当てが無い操作は行ごと出さない）。 */
export function GuideKeys({ actions, text }: { actions: readonly ShortcutAction[]; text: string }) {
  const bindings = useContext(ShortcutBindingsContext);
  const keys = actions.flatMap((action) => bindings[action][0] ?? []);
  if (keys.length === 0) return null;
  return (
    <>
      <dt>{keys.join(" ")}</dt>
      <dd>{text}</dd>
    </>
  );
}

/** 選んでいる所と、使えるキー。 */
export function TimelineEditGuide({
  control,
  rate,
  playing,
  queue,
}: {
  control: TimelineEditControl;
  rate: number;
  playing: boolean;
  /** 頼んだ文字起こし。 */
  queue: { running: boolean; waiting: number };
}) {
  const { active, grip, selection, at } = control;
  if (!active || !selection) return null;
  const { start, end, ranged, segmentIds, chunkIds } = selection;
  const written = segmentIds.length > 0;
  return (
    <>
      <p className={styles.head}>
        <span className={styles.badge}>
          {grip
            ? tr("timelineEdit.edgeOf")
            : ranged
              ? tr("timelineEdit.range")
              : written
                ? tr("timelineEdit.chunk")
                : tr("timelineEdit.gap")}
        </span>
        <span className={styles.span}>
          {!grip && ranged ? `${formatPrecise(start, rate)} – ${formatPrecise(end, rate)}` : formatPrecise(at, rate)}
        </span>
        {!grip && ranged && (
          <span className={styles.delta}>
            {tr("timelineEdit.seconds", { seconds: ((end - start) / rate).toFixed(2) })}
          </span>
        )}
        {grip && grip.moved !== 0 && <span className={styles.delta}>{formatDelta(grip.moved, rate)}</span>}
      </p>
      {(queue.running || queue.waiting > 0) && (
        <p className={styles.queue}>
          {tr("timelineEdit.queueRunning")}
          {queue.waiting > 0 && ` · ${tr("timelineEdit.queued", { count: queue.waiting })}`}
        </p>
      )}
      <dl className={styles.keys}>
        {(queue.running || queue.waiting > 0) && (
          <GuideKeys actions={["undo"]} text={tr("timelineEdit.queueUndo")} />
        )}
        {grip ? (
          <>
            <GuideKeys actions={["boundaryEarlier", "boundaryLater"]} text={tr("timelineEdit.moveEdge")} />
            <GuideKeys
              actions={["boundaryEarlierFine", "boundaryLaterFine"]}
              text={tr("timeline.boundaryGuideFine", { ms: BOUNDARY_FINE_MS })}
            />
            <GuideKeys actions={["boundaryPrev", "boundaryNext"]} text={tr("timeline.boundaryGuideText2")} />
            <GuideKeys actions={["boundaryCommit"]} text={tr("timelineEdit.commit")} />
            <dt>Esc</dt>
            <dd>{grip.moved !== 0 ? tr("timeline.boundaryGuideText5") : tr("timelineEdit.letGo")}</dd>
          </>
        ) : ranged ? (
          <>
            <GuideKeys
              actions={["timelineOpen"]}
              text={written ? tr("timelineEdit.recut") : tr("timelineEdit.cut")}
            />
            {chunkIds.length > 1 && <GuideKeys actions={["timelineMerge"]} text={tr("timelineEdit.merge")} />}
            {written && <GuideKeys actions={["timelineClear"]} text={tr("timelineEdit.clear")} />}
            <GuideKeys actions={["loopFromCaret"]} text={tr("timelineEdit.loop")} />
            <GuideKeys
              actions={["timelineExtendPrevChunk", "timelineExtendNextChunk"]}
              text={tr("shortcutContext.timelineExtendChunk")}
            />
            <dt>Esc</dt>
            <dd>{tr("timelineEdit.unselect")}</dd>
          </>
        ) : (
          <>
            <GuideKeys
              actions={["timelinePrev", "timelineNext"]}
              text={tr("shortcutContext.timelineMove", { s: CURSOR_STEP })}
            />
            <GuideKeys
              actions={["timelinePrevFine", "timelineNextFine"]}
              text={tr("shortcutContext.timelineFine", { s: CURSOR_FINE })}
            />
            <GuideKeys
              actions={["timelinePrevSegment", "timelineNextSegment"]}
              text={tr("shortcutContext.timelineSegment")}
            />
            <GuideKeys
              actions={["timelineExtendPrev", "timelineExtendNext"]}
              text={playing ? tr("timelineEdit.selectPlayed") : tr("shortcutContext.timelineExtend")}
            />
            <GuideKeys actions={["timelineNextGap"]} text={tr("shortcutContext.timelineGap")} />
            <GuideKeys
              actions={["timelineOpen"]}
              text={written ? tr("timelineEdit.split") : tr("timelineEdit.recognizeGap")}
            />
            {written && <GuideKeys actions={["timelineJoinPrev", "timelineClear"]} text={tr("timelineEdit.join")} />}
            <dt>Esc</dt>
            <dd>{tr("shortcutContext.timelineEsc")}</dd>
          </>
        )}
      </dl>
    </>
  );
}
