import type { ChunkEdge, DocumentView, RecognitionLock } from "@desktop-asr/contract";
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
  shortcutActionOf,
  type ShortcutAction,
  type TimelineAction,
} from "../app/keyboardShortcuts.ts";
import { BOUNDARY_FINE_MS } from "../app/limits.ts";
import { ShortcutBindingsContext } from "../app/shortcutHints.tsx";
import {
  boundaryKeyOf,
  gripOf,
  gripRange,
  movedIndex,
  refOf,
  timelineUnits,
  unitIndex,
  unitIndexAt,
  type EditMode,
  type Grip,
  type TimelineUnit,
  type UnitMove,
  type UnitRef,
} from "../app/timelineEdit.ts";
import {
  adjacentBoundary,
  boundaryKeyAction,
  fineBoundaryStep,
  formatDelta,
  formatPrecise,
  timelineBoundaries,
  timelineBoundaryStep,
  type BoundaryKeyAction,
} from "../app/timelineView.ts";
import { keptSpan } from "../app/trim.ts";
import { tr } from "../i18n.ts";
import styles from "./TimelineEdit.module.css";

/** タイムライン編集モードで選んでいる区間。 */
export interface TimelineSelection {
  start: number;
  end: number;
  /** 選んだチャンクの発話（文書順）。文字の無い所だけなら空。 */
  segmentIds: string[];
  chunkIds: string[];
}

const MOVES: Partial<Record<TimelineAction, readonly [UnitMove, boolean]>> = {
  timelinePrev: ["prev", false],
  timelineNext: ["next", false],
  timelineExtendPrev: ["prev", true],
  timelineExtendNext: ["next", true],
  timelinePrevGap: ["prevGap", false],
  timelineNextGap: ["nextGap", false],
  timelineFirst: ["first", false],
  timelineLast: ["last", false],
};

export interface TimelineEditOptions {
  mode: EditMode;
  document: DocumentView | null;
  rate: number;
  pps: number;
  total: number;
  readOnly: boolean;
  locks: readonly RecognitionLock[];
  /** 見える所へスクロールする。 */
  reveal: (from: number, to: number) => void;
  onMode: (mode: EditMode) => void;
  /** 選んだ区間が変わった。 */
  onSelect: (selection: TimelineSelection) => void;
  onMoveEdge: (chunkId: string, edge: ChunkEdge, to: number) => Promise<string | null>;
  onMoveInner: (segmentId: string, to: number) => Promise<string | null>;
  /** 本文へ戻る。`segmentId` があれば、その先頭へ。 */
  onExit: (segmentId: string | null) => void;
  onMerge: (selection: TimelineSelection) => void;
  onClear: (selection: TimelineSelection) => void;
  onCopy: (selection: TimelineSelection) => void;
  /** 文字の無い所を認識して、チャンクを作る。 */
  onCreate: (at: number) => void;
  onProblem: (message: string | null) => void;
}

/** タイムライン編集モード: 選ぶ・端を動かす・キー。 */
export function useTimelineEdit(options: TimelineEditOptions) {
  const { mode, document, rate, pps, total, readOnly, locks, onProblem } = options;
  const bindings = useContext(ShortcutBindingsContext);
  const chunks = useMemo(() => document?.chunks ?? [], [document?.chunks]);
  const segments = useMemo(() => document?.segments ?? [], [document?.segments]);
  const kept = document && keptSpan(document);
  const units = useMemo(
    () => timelineUnits(chunks, segments, kept && { start: kept.start, end: kept.end }, rate),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [chunks, segments, kept?.start, kept?.end, rate],
  );
  const boundaries = useMemo(() => timelineBoundaries(chunks, segments), [chunks, segments]);

  const [selected, setSelected] = useState<{ anchor: UnitRef; focus: UnitRef } | null>(null);
  const [grip, setGrip] = useState<Grip | null>(null);
  /** つかんだ端の仮の位置。動かしていなければ null。 */
  const [to, setTo] = useState<number | null>(null);
  /** モードに入ったときに選んだもの（選び直さずに戻れば、本文の元のカーソルへ戻す）。 */
  const entered = useRef<string | null>(null);
  const cursorRef = useRef<HTMLDivElement>(null);
  const repeats = useRef(0);
  const active = mode === "timeline";

  const indexes = (at = selected) => {
    if (!at || units.length === 0) return null;
    const focus = unitIndex(units, at.focus);
    const anchor = at.anchor === at.focus ? focus : unitIndex(units, at.anchor);
    return { anchor, focus, first: Math.min(anchor, focus), last: Math.max(anchor, focus) };
  };
  const selectionOf = (at = selected): TimelineSelection | null => {
    const found = indexes(at);
    if (!found) return null;
    const chosen = units.slice(found.first, found.last + 1);
    const ids = new Set(chosen.flatMap((u) => u.segmentIds));
    return {
      start: chosen[0]!.start,
      end: chosen.at(-1)!.end,
      segmentIds: segments.filter((s) => ids.has(s.id)).map((s) => s.id),
      chunkIds: chosen.flatMap((u) => u.chunkId ?? []),
    };
  };

  const focusCursor = () => cursorRef.current?.focus({ preventScroll: true });
  const release = () => {
    setGrip(null);
    setTo(null);
  };
  const choose = (anchor: TimelineUnit, focus: TimelineUnit) => {
    release();
    onProblem(null);
    const ref = refOf(focus);
    const next = { anchor: anchor === focus ? ref : refOf(anchor), focus: ref };
    setSelected(next);
    options.reveal(focus.start, focus.end);
  };
  const chooseAt = (at: number): TimelineUnit | null => {
    const unit = units[unitIndexAt(units, at)];
    if (unit) choose(unit, unit);
    return unit ?? null;
  };

  /** タイムライン編集に入り、`at` のものを選ぶ。 */
  const enter = (at: number) => {
    const unit = chooseAt(at);
    if (!unit) {
      onProblem(tr("timelineEdit.nothing"));
      return null;
    }
    if (!active) entered.current = unit.key;
    options.onMode("timeline");
    return unit;
  };
  const latest = useRef({ focusCursor, options });
  latest.current = { focusCursor, options };
  useLayoutEffect(() => {
    if (active) latest.current.focusCursor();
    else {
      setSelected(null);
      setGrip(null);
      setTo(null);
    }
  }, [active]);
  // 操作でチャンクや発話が作り直されたら、選んでいる発話を知らせ直す。
  const chosen = active ? selectionOf() : null;
  const signature = chosen && [chosen.start, chosen.end, ...chosen.segmentIds].join();
  const told = useRef<string | null>(null);
  useEffect(() => {
    if (signature !== null && chosen && told.current !== signature) options.onSelect(chosen);
    told.current = signature;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [signature]);
  // 文書が替わって選ぶものが無くなったら、本文へ戻す。
  const empty = active && units.length === 0;
  useEffect(() => {
    if (empty) latest.current.options.onExit(null);
  }, [empty]);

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
      const { before, target, after } = lock.window;
      return [target, before, after].some((w) => "start" in w && w.start < own.max && w.end > own.min);
    });
    return locked ? tr("timeline.lockReason2") : null;
  };
  const hold = (next: Grip) => {
    const own = gripRange(next, { chunks, segments }, boundaries, rate, total);
    if (!own) return onProblem(tr("timeline.lockReason"));
    onProblem(blocked(own));
    setGrip(next);
    setTo(null);
    options.reveal(own.at, own.at);
  };
  const holdEdge = (edge: ChunkEdge, at = selected) => {
    const found = indexes(at);
    const unit = found && units[edge === "start" ? found.first : found.last];
    if (!unit) return;
    if (unit.chunkId === null) return options.onCreate(unit.start);
    hold({ kind: "edge", chunkId: unit.chunkId, edge });
  };
  const nudge = (position: number) => {
    if (!range) return;
    const reason = blocked(range);
    onProblem(reason);
    if (reason) return;
    const next = Math.round(Math.min(range.max, Math.max(range.min, position)));
    setTo(next);
    options.reveal(next, next);
  };
  const commit = async (own: Grip | null = grip, position = to, at = range?.at) => {
    if (!own || position === null || position === at) return release();
    onProblem(null);
    const problem =
      own.kind === "edge"
        ? await options.onMoveEdge(own.chunkId, own.edge, position)
        : await options.onMoveInner(own.segmentId, position);
    if (problem) onProblem(problem);
    else release();
  };

  const runBoundary = (action: BoundaryKeyAction, repeat: boolean) => {
    if (!grip || !range) return;
    if (action.type === "move") {
      repeats.current = repeat ? repeats.current + 1 : 0;
      const step = action.fine ? fineBoundaryStep(rate) : timelineBoundaryStep(rate, pps, repeats.current);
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
      if (!found) return;
      const unit = units[unitIndexAt(units, found.at - 1)];
      if (unit) choose(unit, unit);
      hold(gripOf(found));
    } else if (action.type === "commit") {
      // 押し続けても、結果を待つ間に同じ移動を重ねて送らない。
      if (!repeat) void commit();
    } else if (to !== null) {
      setTo(null);
      onProblem(null);
    } else release();
  };

  const exit = () => {
    const found = indexes();
    const unit = found && units[found.focus];
    release();
    onProblem(null);
    options.onExit(unit && unit.key !== entered.current ? (unit.segmentIds[0] ?? null) : null);
  };
  const run = (action: TimelineAction) => {
    const found = indexes();
    const selection = selectionOf();
    if (!found || !selection) return;
    const move = MOVES[action];
    if (move) {
      const [how, extend] = move;
      const next = units[movedIndex(units, found.focus, how)]!;
      return choose(extend ? units[found.anchor]! : next, next);
    }
    switch (action) {
      case "timelineEdgeStart":
        return holdEdge("start");
      case "timelineEdgeEnd":
        return holdEdge("end");
      case "timelineOpen": {
        const unit = units[found.focus]!;
        if (unit.chunkId === null) return options.onCreate(unit.start);
        return exit();
      }
      case "timelineMerge":
        if (selection.chunkIds.length < 2) return onProblem(tr("timelineEdit.mergeNeedsTwo"));
        return options.onMerge(selection);
      case "timelineClear":
        if (selection.segmentIds.length > 0) options.onClear(selection);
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
      if (units.length > 0) choose(units[0]!, units.at(-1)!);
      return;
    }
    if (combo === "Ctrl+C") {
      take();
      const selection = selectionOf();
      if (selection && selection.segmentIds.length > 0) options.onCopy(selection);
      return;
    }
    if (grip) {
      const action = boundaryKeyAction(event.nativeEvent, bindings);
      if (action) {
        take();
        runBoundary(action, event.repeat);
        return;
      }
    } else if (combo === "Escape") {
      take();
      exit();
      return;
    }
    const action = shortcutActionOf(combo, bindings, ["timeline"]);
    if (action === "none") return;
    // 端をつかんでいる間は、もう一方の端への持ち替えだけを受ける。
    if (grip && action !== "timelineEdgeStart" && action !== "timelineEdgeEnd") return;
    take();
    if (!event.repeat || MOVES[action as TimelineAction]) run(action as TimelineAction);
  };

  /** 端のドラッグ。離した所で決める。 */
  const dragged = useRef<{ edge: Grip; at: number; to: number; range: { min: number; max: number } } | null>(null);
  const dragProps = (unit: TimelineUnit, edge: ChunkEdge, sampleAt: (clientY: number) => number) => ({
    onPointerDown: (event: PointerEvent<HTMLElement>) => {
      event.stopPropagation();
      if (event.button !== 0 || unit.chunkId === null) return;
      event.preventDefault();
      focusCursor();
      const next: Grip = { kind: "edge", chunkId: unit.chunkId, edge };
      const own = gripRange(next, { chunks, segments }, boundaries, rate, total);
      hold(next);
      if (!own || blocked(own)) return;
      dragged.current = { edge: next, at: own.at, to: own.at, range: own };
      event.currentTarget.setPointerCapture(event.pointerId);
    },
    onPointerMove: (event: PointerEvent<HTMLElement>) => {
      const now = dragged.current;
      if (!now || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
      now.to = Math.round(Math.min(now.range.max, Math.max(now.range.min, sampleAt(event.clientY))));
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

  const found = active ? indexes() : null;
  const focusUnit = found ? units[found.focus]! : null;
  const extended = found !== null && found.anchor !== found.focus;
  const at = range
    ? (to ?? range.at)
    : focusUnit && (found!.focus > found!.anchor ? focusUnit.end : focusUnit.start);

  return {
    active: active && focusUnit !== null,
    cursorRef,
    /** カーソルの位置。 */
    at: at ?? 0,
    grip: range && { moved: to !== null ? to - range.at : 0 },
    unit: focusUnit,
    extended,
    selection: chosen,
    selectionNow: selectionOf,
    onKeyDown,
    dragProps,
    enter,
    exit,
    focusCursor,
    chooseAt,
    step: (direction: -1 | 1): TimelineSelection | null => {
      const now = indexes();
      const next = now && units[movedIndex(units, now.focus, direction < 0 ? "prev" : "next")];
      if (!next) return null;
      choose(next, next);
      return selectionOf({ anchor: refOf(next), focus: refOf(next) });
    },
    /** `at` にいちばん近い、選んでいるもの（無ければ `at` のもの）の端をつかむ。 */
    holdNearest: (near: number) => {
      const now = active && indexes();
      const unit = now ? units[now.focus]! : enter(near);
      if (!unit) return;
      const edge = Math.abs(unit.end - near) <= Math.abs(near - unit.start) ? "end" : "start";
      holdEdge(edge, { anchor: refOf(unit), focus: refOf(unit) });
    },
  };
}

export type TimelineEditControl = ReturnType<typeof useTimelineEdit>;

/** 選んだ区間の囲みと、編集する位置を示すカーソル。 */
export function TimelineCursor({
  control,
  rate,
  toY,
  sampleAt,
}: {
  control: TimelineEditControl;
  rate: number;
  toY: (samples: number) => number;
  sampleAt: (clientY: number) => number;
}) {
  const { active, at, grip, unit, extended, selection } = control;
  if (!active || !unit || !selection) return null;
  const top = toY(selection.start);
  const name = unit.chunkId === null ? tr("timelineEdit.gap") : tr("timelineEdit.chunk");
  return (
    <>
      <div
        className={[styles.range, unit.chunkId === null ? styles.gap : ""].filter(Boolean).join(" ")}
        style={{ top, height: Math.max(3, toY(selection.end) - top) }}
        data-timeline-selection=""
        aria-hidden="true"
      />
      {!extended &&
        unit.chunkId !== null &&
        (["start", "end"] as const).map((edge) => (
          <div
            key={edge}
            className={styles.edge}
            style={{ top: toY(unit[edge]) }}
            data-timeline-edge={edge}
            title={tr("timelineEdit.dragEdge")}
            onClick={(event) => event.stopPropagation()}
            onDoubleClick={(event) => event.stopPropagation()}
            {...control.dragProps(unit, edge, sampleAt)}
          />
        ))}
      <div
        ref={control.cursorRef}
        // 位置が変わるたびに点滅を始めから（本文のカーソルと同じく、動かした直後は点いている）。
        className={[styles.cursor, grip ? styles.held : ""].filter(Boolean).join(" ")}
        style={{ top: toY(at) }}
        role="slider"
        tabIndex={0}
        data-timeline-cursor={grip ? "edge" : "unit"}
        aria-label={grip ? tr("timelineEdit.edgeOf", { name }) : name}
        aria-orientation="vertical"
        aria-valuemin={0}
        aria-valuemax={Math.round(selection.end)}
        aria-valuenow={Math.round(at)}
        aria-valuetext={formatPrecise(at, rate)}
        onKeyDown={control.onKeyDown}
      >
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

/** 選んでいる区間と、使えるキー。 */
export function TimelineEditGuide({ control, rate }: { control: TimelineEditControl; rate: number }) {
  const { grip, unit, selection, at } = control;
  if (!unit || !selection) return null;
  const gap = unit.chunkId === null;
  const count = selection.chunkIds.length;
  return (
    <>
      <p className={styles.head}>
        <span className={styles.badge}>
          {count > 1
            ? tr("timelineEdit.chunks", { count })
            : gap
              ? tr("timelineEdit.gap")
              : tr("timelineEdit.chunk")}
        </span>
        <span className={styles.span}>
          {grip
            ? formatPrecise(at, rate)
            : `${formatPrecise(selection.start, rate)} – ${formatPrecise(selection.end, rate)}`}
        </span>
        {grip && grip.moved !== 0 && <span className={styles.delta}>{formatDelta(grip.moved, rate)}</span>}
      </p>
      <dl className={styles.keys}>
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
        ) : (
          <>
            <GuideKeys actions={["timelinePrev", "timelineNext"]} text={tr("shortcutContext.timelineMove")} />
            {gap ? (
              <GuideKeys actions={["timelineOpen"]} text={tr("timelineNewChunk.recognize")} />
            ) : (
              <>
                <GuideKeys actions={["timelineEdgeStart", "timelineEdgeEnd"]} text={tr("shortcutContext.timelineEdge")} />
                {count > 1 && <GuideKeys actions={["timelineMerge"]} text={tr("timelineEdit.merge")} />}
                <GuideKeys actions={["timelineClear"]} text={tr("timelineEdit.clear")} />
                <GuideKeys actions={["timelineOpen"]} text={tr("timelineEdit.open")} />
              </>
            )}
            <GuideKeys actions={["loopFromCaret"]} text={tr("shortcutContext.timelineLoop")} />
            <dt>Esc</dt>
            <dd>{tr("shortcutContext.timelineEsc")}</dd>
          </>
        )}
      </dl>
    </>
  );
}
