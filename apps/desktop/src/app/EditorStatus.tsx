import { useEffect } from "react";
import { StatusBar, type StatusBarProps } from "../components/StatusBar.tsx";
import { editorStateLabel } from "./editorState.ts";
import { formatClock } from "./format.ts";
import styles from "./MainEditor.module.css";
import { segmentAt } from "./playbackMode.ts";
import { proofPercent } from "./useProofreading.ts";
import { useStreamValue, type StreamStore } from "./useStreamVisuals.ts";

/**
 * 再生中の発話を本文で示す（`data-playing`）。キャレットは動かさず、発話が画面の外へ出たら
 * 見える所まで寄せる（打ち込みの邪魔をしない）。描き直しを避けて DOM の印だけを付け替える。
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
    // 本文を打ち込んでいるあいだは画面を動かさない（キャレットの所に留まる）。
    const typing = Boolean(
      (window.document.activeElement as HTMLElement | null)?.closest?.("[contenteditable='true']"),
    );
    els[0]?.scrollIntoView?.({ block: typing ? "nearest" : "center", behavior: "smooth" });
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
  store,
  sampleRate,
  reviewCount,
  proofread,
  state,
  onNextReview,
  onNextUnproofed,
}: {
  store: StreamStore;
  sampleRate: number;
  reviewCount: number;
  proofread: { done: number; total: number };
  state: Parameters<typeof editorStateLabel>[0];
  onNextReview: () => void;
  onNextUnproofed: () => void;
}) {
  return (
    <>
      <button
        type="button"
        className={styles.review}
        disabled={reviewCount === 0}
        title="次の要確認箇所へ（提案・自動置換・未割当・ロック）"
        onClick={onNextReview}
      >
        要確認 {reviewCount}
      </button>
      {proofread.total > 0 && (
        <button
          type="button"
          className={styles.review}
          title={`校正済み ${proofread.done} / ${proofread.total}。押すと次の未校正の発話へ（Ctrl+Enter で校正済みにする）`}
          onClick={onNextUnproofed}
        >
          校正 {proofPercent(proofread.done, proofread.total)}%
        </button>
      )}
      <span className={styles.position}>
        <PlaybackClock store={store} sampleRate={sampleRate} />
      </span>
      <span>{editorStateLabel(state)}</span>
    </>
  );
}
