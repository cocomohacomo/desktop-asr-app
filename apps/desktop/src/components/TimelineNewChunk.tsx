import type { DocumentView, SampleSpan } from "@desktop-asr/contract";
import {
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
} from "react";
import {
  boundaryKeyAction,
  fineBoundaryStep,
  formatPrecise,
  timelineBoundaryStep,
  type BoundaryKeyAction,
} from "../app/timelineView.ts";
import { draggedSpan, emptyGaps, firstSpan, gapAt, movedEdge, nearestGap } from "../app/newChunk.ts";
import { comboFromEvent, shortcutActionOf } from "../app/keyboardShortcuts.ts";
import { ShortcutBindingsContext } from "../app/shortcutHints.tsx";
import { keptSpan } from "../app/trim.ts";
import { tr } from "../i18n.ts";
import { Button } from "./Button.tsx";
import styles from "./TimelineNewChunk.module.css";

type Edge = "start" | "end";
const EDGES: readonly Edge[] = ["start", "end"];
/** 認識が終わってから、結果が文書に入るのを待つ長さ（ms）。 */
const RESULT_WAIT = 500;

export interface NewChunkDraft {
  gap: SampleSpan;
  span: SampleSpan;
  /** 文字を打つ欄を出している。 */
  typing: boolean;
  /** ドラッグで範囲を引いている。 */
  dragging?: boolean;
  /** 認識を頼んで、結果を待っている。 */
  waiting?: boolean;
  error?: string;
}

/** 文字の無い所に新しいチャンクを作る操作（範囲を選ぶ・直す・作る・結果を待つ）。 */
export function useNewChunk({
  document,
  rate,
  blocked,
  recognizing,
  onCreate,
  onCreated,
  onProblem,
}: {
  document: DocumentView | null;
  rate: number;
  /** 作れない理由（読み取り専用・録音中など）。 */
  blocked: string | null;
  /** 認識している。 */
  recognizing: boolean;
  /** `text` が無ければ認識して作る。拒否されたら理由を返す。 */
  onCreate: (span: SampleSpan, text: string | null) => Promise<string | null>;
  /** 作った発話。 */
  onCreated: (segmentId: string) => void;
  onProblem: (message: string) => void;
}) {
  const [draft, setDraft] = useState<NewChunkDraft | null>(null);
  const segments = document?.segments ?? [];
  const gaps = () => {
    const kept = document && keptSpan(document);
    return kept ? emptyGaps(segments, kept, rate) : [];
  };

  // 待っている間に、範囲へ発話が入ったら出来上がり。入らずに終わったら、手で打てるように戻す。
  const { waiting, span } = draft ?? {};
  const made = span && segments.find((s) => s.start < span.end && span.start < s.end)?.id;
  const callbacks = useRef({ onCreated });
  callbacks.current = { onCreated };
  useEffect(() => {
    if (!waiting) return;
    if (made) {
      setDraft(null);
      callbacks.current.onCreated(made);
      return;
    }
    if (recognizing) return;
    const timer = window.setTimeout(
      () => setDraft((d) => d && { ...d, waiting: false, typing: true }),
      RESULT_WAIT,
    );
    return () => window.clearTimeout(timer);
  }, [waiting, made, recognizing]);
  // ほかの操作で発話ができた・音声が替わった・録音が始まったら、やめる。
  const lost =
    draft !== null &&
    !waiting &&
    (blocked !== null ||
      made !== undefined ||
      draft.span.end > (document?.audio?.totalSamples ?? 0));
  useEffect(() => {
    if (lost) setDraft(null);
  }, [lost]);

  const send = async (made: NewChunkDraft, text: string | null) => {
    setDraft({ ...made, waiting: true, error: undefined });
    const problem = await onCreate(made.span, text);
    if (problem) setDraft((d) => d && { ...d, waiting: false, error: problem });
  };

  return {
    draft,
    /** その時刻に作れるか。 */
    canCreateAt: (at: number) => gapAt(gaps(), at) !== null,
    /** `at` の空いた所（`near` なら、無ければ近い所）を選ぶ。 */
    open: (at: number, near = false): SampleSpan | null => {
      if (blocked) {
        onProblem(blocked);
        return null;
      }
      const all = gaps();
      const gap = gapAt(all, at) ?? (near ? nearestGap(all, at) : null);
      if (!gap) {
        onProblem(near ? tr("timelineNewChunk.noGap") : tr("timelineNewChunk.notEmpty"));
        return null;
      }
      const next = firstSpan(gap, Math.min(Math.max(at, gap.start), gap.end), rate);
      setDraft({ gap, span: next, typing: false });
      return next;
    },
    /** `at` の空いた所を、範囲を直さずに認識する。 */
    recognizeAt: (at: number) => {
      if (blocked) return onProblem(blocked);
      const gap = gapAt(gaps(), at);
      if (!gap) return onProblem(tr("timelineNewChunk.notEmpty"));
      void send({ gap, span: firstSpan(gap, at, rate), typing: false }, null);
    },
    /** `from` から `to` までドラッグで引いた。 */
    drag: (from: number, to: number, done: boolean) => {
      const gap = blocked ? null : gapAt(gaps(), from);
      if (!gap) {
        if (done) onProblem(blocked ?? tr("timelineNewChunk.notEmpty"));
        return;
      }
      setDraft({ gap, span: draggedSpan(gap, from, to, rate), typing: false, dragging: !done });
    },
    move: (edge: Edge, to: (now: number) => number) =>
      setDraft((d) =>
        d && !d.waiting
          ? {
              ...d,
              error: undefined,
              span: movedEdge(d.span, d.gap, edge, to(d.span[edge]), rate),
            }
          : d,
      ),
    type: () => setDraft((d) => d && { ...d, typing: true, error: undefined }),
    cancel: () => setDraft(null),
    create: async (text: string | null) => {
      if (draft && !draft.waiting) await send(draft, text);
    },
  };
}

export type NewChunkControl = ReturnType<typeof useNewChunk>;

/** タイムラインに重ねる、作る範囲と上下のつまみ。 */
export function NewChunkRange({
  control,
  rate,
  toY,
  sampleAt,
  onKeyDown,
}: {
  control: NewChunkControl;
  rate: number;
  toY: (samples: number) => number;
  sampleAt: (clientY: number) => number;
  onKeyDown: (event: KeyboardEvent<HTMLElement>, edge: Edge) => void;
}) {
  const { draft, move } = control;
  if (!draft) return null;
  const { span, gap, waiting } = draft;
  const onPointerDown = (event: PointerEvent<HTMLElement>) => {
    event.stopPropagation();
    if (event.button === 0) event.currentTarget.setPointerCapture(event.pointerId);
  };
  return (
    <>
      <div
        className={[styles.range, waiting ? styles.waiting : ""].filter(Boolean).join(" ")}
        data-new-chunk=""
        style={{ top: toY(span.start), height: Math.max(2, toY(span.end) - toY(span.start)) }}
        aria-hidden="true"
      />
      {!waiting &&
        EDGES.map((edge) => (
          <div
            key={edge}
            role="slider"
            tabIndex={0}
            data-new-chunk-edge={edge}
            aria-label={edge === "start" ? tr("timelineNewChunk.start") : tr("timelineNewChunk.end")}
            aria-orientation="vertical"
            aria-valuemin={gap.start}
            aria-valuemax={gap.end}
            aria-valuenow={span[edge]}
            aria-valuetext={formatPrecise(span[edge], rate)}
            className={[styles.handle, styles[edge]].join(" ")}
            style={{ top: toY(span[edge]) }}
            onPointerDown={onPointerDown}
            onPointerMove={(event) => {
              if (!event.currentTarget.hasPointerCapture(event.pointerId)) return;
              const at = sampleAt(event.clientY);
              move(edge, () => at);
            }}
            onClick={(event) => event.stopPropagation()}
            onKeyDown={(event) => onKeyDown(event, edge)}
          />
        ))}
    </>
  );
}

/** 作る範囲の時刻と、作り方のボタン（本文の上に重ねる）。 */
export function NewChunkPanel({
  control,
  rate,
  recognizeBlocked,
  onKeyDown,
  onExit,
}: {
  control: NewChunkControl;
  rate: number;
  /** 認識できない理由（音声認識を使えないなど）。 */
  recognizeBlocked: string | null;
  /** やめて本文へ戻る。 */
  onExit: () => void;
  onKeyDown: (event: KeyboardEvent<HTMLElement>, edge: Edge) => void;
}) {
  const { draft, create, type } = control;
  const cancel = () => {
    control.cancel();
    onExit();
  };
  const bindings = useContext(ShortcutBindingsContext);
  const panel = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const [text, setText] = useState("");
  const shown = draft !== null && !draft.dragging && !draft.waiting;
  const typing = draft?.typing ?? false;
  useLayoutEffect(() => {
    if (shown) (typing ? input.current : panel.current)?.focus({ preventScroll: true });
  }, [shown, typing]);
  if (!draft || draft.dragging) return null;
  const { span, error, waiting } = draft;
  const keys = [...bindings.boundaryEarlier, ...bindings.boundaryLater].join(" ");
  const sides = [...bindings.timelineEdgeStart, ...bindings.timelineEdgeEnd].join(" ");
  return (
    <div
      ref={panel}
      className={styles.panel}
      role="dialog"
      aria-label={tr("timelineNewChunk.title")}
      data-new-chunk-panel=""
      data-shortcut-context="menu"
      tabIndex={-1}
      onKeyDown={(event) => {
        if (event.target === input.current) {
          if (event.nativeEvent.isComposing) return;
          if (event.key === "Escape") cancel();
          else if (event.key !== "Enter") return;
          else if (text.trim()) void create(text);
          event.preventDefault();
          event.stopPropagation();
        } else if ((event.target as HTMLElement).closest("button") && /^(Enter| )$/.test(event.key)) {
          event.stopPropagation();
        } else onKeyDown(event, "end");
      }}
    >
      <p className={styles.head}>
        <span className={styles.name}>{tr("timelineNewChunk.title")}</span>
        <span className={styles.time}>
          {formatPrecise(span.start, rate)} – {formatPrecise(span.end, rate)}
        </span>
        <span className={styles.length}>
          {tr("timelineNewChunk.length", { seconds: ((span.end - span.start) / rate).toFixed(1) })}
        </span>
      </p>
      {error && (
        <p className={styles.error} role="alert">
          {error}
        </p>
      )}
      {waiting ? (
        <p className={styles.hint} role="status">
          {tr("timelineNewChunk.waiting")}
        </p>
      ) : (
        <>
          {typing && (
            <div className={styles.row}>
              <input
                ref={input}
                className={styles.input}
                value={text}
                aria-label={tr("timelineNewChunk.text")}
                placeholder={tr("timelineNewChunk.text")}
                onChange={(event) => setText(event.target.value)}
              />
              <Button variant="primary" disabled={!text.trim()} onClick={() => void create(text)}>
                {tr("timelineNewChunk.insert")}
              </Button>
            </div>
          )}
          <div className={styles.row}>
            <Button
              variant={typing ? "default" : "primary"}
              disabled={recognizeBlocked !== null}
              title={recognizeBlocked ?? undefined}
              onClick={() => void create(null)}
            >
              {tr("timelineNewChunk.recognize")}
            </Button>
            {!typing && <Button onClick={type}>{tr("timelineNewChunk.type")}</Button>}
            <Button onClick={cancel}>{tr("common.quit")}</Button>
          </div>
          <p className={styles.hint}>
            {typing
              ? tr("timelineNewChunk.typingHint")
              : tr("timelineNewChunk.hint", {
                  keys: keys && tr("timeline.buttonTitle2", { boundaryKeys: keys }),
                  sides: sides && tr("timelineNewChunk.sides", { sides }),
                })}
          </p>
        </>
      )}
    </div>
  );
}

/** 範囲を直すキー（境界を動かすキーと同じ）。どちらの端を動かすかは ←→ で替える。 */
export function useNewChunkKeys(
  control: NewChunkControl,
  { rate, pps, onExit }: { rate: number; pps: number; onExit: () => void },
) {
  const bindings = useContext(ShortcutBindingsContext);
  const repeats = useRef(0);
  return (event: KeyboardEvent<HTMLElement>, edge: Edge) => {
    // Tab では、つまみとボタンを順に移る（端の切り替えには使わない）。
    if (event.key === "Tab") return;
    const side = shortcutActionOf(comboFromEvent(event.nativeEvent), bindings, ["timeline"]);
    const action: BoundaryKeyAction | null =
      side === "timelineEdgeStart" || side === "timelineEdgeEnd"
        ? { type: "go", direction: side === "timelineEdgeStart" ? "prev" : "next", chunkOnly: false }
        : boundaryKeyAction(event.nativeEvent, bindings);
    if (!action) return;
    event.preventDefault();
    event.stopPropagation();
    if (action.type === "move") {
      repeats.current = event.repeat ? repeats.current + 1 : 0;
      const step = action.fine
        ? fineBoundaryStep(rate)
        : timelineBoundaryStep(rate, pps, repeats.current);
      control.move(edge, (now) => now + action.direction * step);
    } else if (action.type === "go") {
      const next = action.direction === "prev" ? "start" : "end";
      window.document.querySelector<HTMLElement>(`[data-new-chunk-edge="${next}"]`)?.focus({
        preventScroll: true,
      });
    } else if (action.type === "cancel") {
      control.cancel();
      onExit();
    } else if (!event.repeat) void control.create(null);
  };
}
