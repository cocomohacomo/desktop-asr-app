import { t } from "../locales/index.ts";
import type { DocumentView, SampleSpan } from "@desktop-asr/contract";
import { useContext, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { ShortcutBindingsContext } from "../app/shortcutHints.tsx";
import { boundaryKeyAction, fineBoundaryStep, formatPrecise, timelineBoundaryStep } from "../app/timelineView.ts";
import { keptSpan, movedSpan, trimTarget, type TrimEdge } from "../app/trim.ts";
import styles from "./TimelineTrim.module.css";

export interface TimelineTrimProps {
  document: DocumentView;
  pps: number;
  toY: (samples: number) => number;
  /** 画面の y（px）の時刻（サンプル）。 */
  sampleAt: (clientY: number) => number;
  /** 切り取れない理由（録音中・読み取り専用など）。 */
  blocked: string | null;
  /** 残す範囲を決める（null は切り取りをやめる）。 */
  onTrim: (keep: SampleSpan | null) => void;
  /** つまみから本文へ戻る（Esc）。 */
  onExit: () => void;
}

const EDGES: readonly TrimEdge[] = ["start", "end"];

/**
 * タイムラインの先頭と末尾のつまみ。ドラッグか境界を動かすキーで内側へ動かすと、その外側を切り取る。
 * 動かしている間は表示だけで、離すか、境界を確定するキーで決める。切り取る所は斜線で覆う。
 */
export function TimelineTrim({
  document,
  pps,
  toY,
  sampleAt,
  blocked,
  onTrim,
  onExit,
}: TimelineTrimProps) {
  const bindings = useContext(ShortcutBindingsContext);
  const moveKeys = [...bindings.boundaryEarlier, ...bindings.boundaryLater].join(" ");
  const [draft, setDraft] = useState<{ edge: TrimEdge; span: SampleSpan } | null>(null);
  const draftRef = useRef(draft);
  const show = (next: typeof draft) => {
    draftRef.current = next;
    setDraft(next);
  };
  const repeats = useRef(0);
  // 動かしている間に録音・保存が始まったら、やめる。
  useEffect(() => {
    if (blocked) show(null);
  }, [blocked]);

  // 時刻は、動かしているつまみの右（タイムラインの外）に出す。
  const timeRef = useRef<HTMLSpanElement>(null);
  const handles = useRef<Partial<Record<TrimEdge, HTMLDivElement | null>>>({});
  useLayoutEffect(() => {
    const handle = draft && handles.current[draft.edge];
    const time = timeRef.current;
    if (!handle || !time) return;
    const box = handle.getBoundingClientRect();
    const line = draft.edge === "start" ? box.bottom : box.top;
    time.style.left = `${box.right + 6}px`;
    time.style.top = `${line - time.offsetHeight / 2}px`;
  });

  const kept = keptSpan(document);
  const { audio } = document;
  if (!audio || !kept) return null;
  const rate = audio.sampleRate;
  const span = draft?.span ?? kept;

  const move = (edge: TrimEdge, at: number) => {
    const next = movedSpan(document, edge, at);
    if (next) show({ edge, span: next });
  };
  const commit = () => {
    const moved = draftRef.current;
    show(null);
    if (!moved || moved.span[moved.edge] === kept[moved.edge]) return;
    onTrim(trimTarget(document, moved.span));
  };
  const onKeyDown = (event: KeyboardEvent, edge: TrimEdge) => {
    const action = boundaryKeyAction(event.nativeEvent, bindings);
    if (action?.type === "move") {
      if (blocked) return;
      repeats.current = event.repeat ? repeats.current + 1 : 0;
      const step = action.fine
        ? fineBoundaryStep(rate)
        : timelineBoundaryStep(rate, pps, repeats.current);
      move(edge, span[edge] + action.direction * step);
    } else if (action?.type === "commit") commit();
    else if (action?.type === "cancel") {
      if (draftRef.current) show(null);
      else onExit();
    } else return;
    event.preventDefault();
    event.stopPropagation();
  };
  const onPointerDown = (event: PointerEvent<HTMLElement>) => {
    event.stopPropagation();
    if (event.button !== 0 || blocked) return;
    event.currentTarget.setPointerCapture(event.pointerId);
  };

  return (
    <>
      {span.start > 0 && (
        <div
          className={styles.cut}
          style={{ top: 0, height: toY(span.start) }}
          aria-hidden="true"
        />
      )}
      {span.end < audio.totalSamples && (
        <div className={styles.cut} style={{ top: toY(span.end), bottom: 0 }} aria-hidden="true" />
      )}
      {EDGES.map((edge) => {
        const name = edge === "start" ? t("timelineTrim.handleHead") : t("timelineTrim.handleTail");
        const outside = edge === "start" ? t("timelineTrim.outsideBefore") : t("timelineTrim.outsideAfter");
        const time = formatPrecise(span[edge], rate);
        return (
          <div
            key={edge}
            ref={(el) => {
              handles.current[edge] = el;
            }}
            role="slider"
            tabIndex={blocked ? -1 : 0}
            data-trim-edge={edge}
            aria-label={name}
            aria-orientation="vertical"
            aria-valuemin={0}
            aria-valuemax={audio.totalSamples}
            aria-valuenow={span[edge]}
            aria-valuetext={time}
            aria-disabled={blocked !== null}
            title={
              blocked ??
              t("timelineTrim.title", {
                name,
                time,
                outside,
                boundaryKeys: moveKeys && t("timeline.orBoundaryKeys", { boundaryKeys: moveKeys }),
              })
            }
            className={[styles.handle, styles[edge], draft?.edge === edge ? styles.moving : ""]
              .filter(Boolean)
              .join(" ")}
            style={{ top: toY(span[edge]) }}
            onPointerDown={onPointerDown}
            onPointerMove={(event) => {
              if (event.currentTarget.hasPointerCapture(event.pointerId)) {
                move(edge, sampleAt(event.clientY));
              }
            }}
            onPointerUp={commit}
            onPointerCancel={() => show(null)}
            onClick={(event) => event.stopPropagation()}
            onKeyDown={(event) => onKeyDown(event, edge)}
            onBlur={commit}
          />
        );
      })}
      {draft && (
        <span ref={timeRef} className={styles.time} role="status">
          {formatPrecise(draft.span[draft.edge], rate)}
        </span>
      )}
    </>
  );
}
