import { useEffect } from "react";
import { StatusBar, type StatusBarProps } from "../components/StatusBar.tsx";
import { editorStateLabel } from "./editorState.ts";
import { formatClock } from "./format.ts";
import styles from "./MainEditor.module.css";
import type { EditMode } from "./timelineEdit.ts";
import { useShortcutHint, useShortcutKeys } from "./shortcutHints.tsx";
import { segmentAt } from "./playbackMode.ts";
import { proofPercent } from "./useProofreading.ts";
import { useStreamValue, type StreamStore } from "./useStreamVisuals.ts";
import { tr } from "../i18n.ts";

/**
 * 再生中の発話を本文で示す（`data-playing`）。キャレットも画面の位置も動かさない（見たい所は利用者が
 * 動かす）。描き直しを避けて DOM の印だけを付け替える。
 */
export function PlayingHighlight({
  store,
  segments,
  active,
}: {
  store: StreamStore;
  segments: readonly { id: string; start: number; end: number }[];
  active: boolean;
}) {
  const position = useStreamValue(store, (v) => v.playbackPosition);
  const id = active ? segmentAt(segments, position) : null;
  useEffect(() => {
    if (!id) return;
    const els = window.document.querySelectorAll<HTMLElement>(
      `[data-segment="${CSS.escape(id)}"]`,
    );
    els.forEach((el) => el.setAttribute("data-playing", ""));
    return () => els.forEach((el) => el.removeAttribute("data-playing"));
  }, [id]);
  return null;
}

function PlaybackClock({
  store,
  sampleRate,
}: {
  store: StreamStore;
  sampleRate: number;
}) {
  const position = useStreamValue(store, (v) => v.playbackPosition);
  return <>{formatClock(position, sampleRate)}</>;
}

export function StreamStatusBar({
  store,
  ...props
}: Omit<StatusBarProps, "inputLevel"> & { store: StreamStore }) {
  const inputLevel = useStreamValue(store, (v) => v.inputLevel);
  return <StatusBar {...props} inputLevel={inputLevel} />;
}

/** ステータスバーの右: 要確認・校正の進み・再生位置・編集の状態。 */
export function EditorStatusItems({
  editMode,
  onToggleMode,
  store,
  sampleRate,
  reviewCount,
  proofread,
  state,
  onNextReview,
  onNextUnproofed,
}: {
  editMode: EditMode;
  /** 編集する対象を切り替える（音声が無ければ渡さない）。 */
  onToggleMode?: () => void;
  store: StreamStore;
  sampleRate: number;
  reviewCount: number;
  proofread: { done: number; total: number };
  state: Parameters<typeof editorStateLabel>[0];
  onNextReview: () => void;
  onNextUnproofed: () => void;
}) {
  const nextKey = useShortcutKeys("nextUnproofed");
  const markKey = useShortcutKeys("toggleProofread");
  const modeHint = useShortcutHint(tr("editorStatus.modeHint"), "toggleEditMode");
  const reviewHint = useShortcutHint(tr("editorStatus.reviewHintUseShortcutHint"), "nextReview");
  return (
    <>
      <button
        type="button"
        className={[styles.review, styles.mode, editMode === "timeline" ? styles.timelineMode : ""].filter(Boolean).join(" ")}
        disabled={!onToggleMode}
        title={modeHint}
        data-edit-mode={editMode}
        onClick={onToggleMode}
      >
        {editMode === "timeline" ? tr("editorStatus.modeTimeline") : tr("editorStatus.modeSegment")}
      </button>
      <button
        type="button"
        className={styles.review}
        disabled={reviewCount === 0}
        title={reviewHint}
        onClick={onNextReview}
      >
        {tr("editorStatus.editorStatusItemsText", { reviewCount })}
      </button>
      {proofread.total > 0 && (
        <button
          type="button"
          className={styles.review}
          title={tr("editorStatus.buttonTitle", { done: proofread.done, total: proofread.total, nextKey, markKey })}
          onClick={onNextUnproofed}
        >
          {tr("editorStatus.editorStatusItemsText2", { proofPercent: proofPercent(proofread.done, proofread.total) })}
        </button>
      )}
      <span className={styles.position}>
        <PlaybackClock store={store} sampleRate={sampleRate} />
      </span>
      <span>{editorStateLabel(state)}</span>
    </>
  );
}
