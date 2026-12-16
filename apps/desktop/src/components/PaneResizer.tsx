import { useRef, type KeyboardEvent, type PointerEvent } from "react";
import {
  PANE_LIMITS,
  PANE_PRESETS,
  resizeByKey,
  type PaneSide,
} from "../app/layoutPrefs.ts";
import styles from "./PaneResizer.module.css";

export interface PaneResizerProps {
  side: PaneSide;
  width: number;
  /** ドラッグ・キー操作の途中（保存しない）。 */
  onResize: (width: number) => void;
  /** 操作を終えたとき（保存する）。 */
  onCommit: (width: number) => void;
}

/**
 * ペインの境界（§16.20.1, R1）。ドラッグ・←/→・Home（標準幅）・ダブルクリック（標準幅）。
 * ワークスペースの上に重ねて置く（グリッドの列は増やさない）。
 */
export function PaneResizer({
  side,
  width,
  onResize,
  onCommit,
}: PaneResizerProps) {
  const drag = useRef<{ x: number; width: number; last: number } | null>(
    null,
  );
  const label = side === "left" ? "左ペインの幅" : "右ペインの幅";

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture?.(event.pointerId);
    drag.current = { x: event.clientX, width, last: width };
  };
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    const dx = event.clientX - d.x;
    d.last = d.width + (side === "left" ? dx : -dx);
    onResize(d.last);
  };
  const onPointerUp = () => {
    const d = drag.current;
    if (!d) return;
    drag.current = null;
    onCommit(d.last);
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const next = resizeByKey(side, width, event.key);
    if (next == null) return;
    event.preventDefault();
    event.stopPropagation();
    onCommit(next);
  };

  return (
    <div
      className={`${styles.resizer} ${side === "left" ? styles.left : styles.right}`}
      style={side === "left" ? { left: width } : { right: width }}
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuenow={width}
      aria-valuemin={PANE_LIMITS[side].min}
      aria-valuemax={PANE_LIMITS[side].max}
      tabIndex={0}
      title={`${label}（ドラッグ・←→で変更、ダブルクリック・Home で標準幅）`}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onDoubleClick={() => onCommit(PANE_PRESETS[side].standard)}
      onKeyDown={onKeyDown}
    />
  );
}
