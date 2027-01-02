import type { LoopMode, SegmentView, TextPos } from "@desktop-asr/contract";
import { useEffect, useRef, type RefObject } from "react";
import { hasLoopPoints, nextLoopMode, segmentAt } from "./playbackMode.ts";
import { getUiPrefs } from "./uiPrefs.ts";
import type { DocumentSession } from "./useDocumentSession.ts";
import type { SelectionLoop } from "./useSelectionLoop.ts";
import type { StreamStore } from "./useStreamVisuals.ts";
import { RATE_MAX, RATE_MIN, RATE_STEP, VOLUME_STEP_PERCENT } from "./limits.ts";
import { tr } from "../i18n.ts";

/** 再生・頭出し・ループの操作。 */
export function usePlaybackCommands({
  session,
  loopSelection,
  timelineStart,
  timelineRanged,
  stream,
  segments,
  activeSegmentId,
  caretPosition,
  spaceHeld,
}: {
  session: DocumentSession;
  /** 選んだ範囲があれば、その A-B を鳴らせるようにする。 */
  loopSelection: () => Promise<SelectionLoop>;
  /** タイムライン編集で鳴らし始める所（範囲の始まり、無ければカーソル）。セグメント編集なら null。 */
  timelineStart: () => number | null;
  /** タイムライン編集で範囲を選んでいる。 */
  timelineRanged: () => boolean;
  stream: StreamStore;
  segments: readonly SegmentView[];
  activeSegmentId: string | null;
  /** キャレット（範囲選択ならその始まり）の文書での位置。本文に無ければ null。 */
  caretPosition: () => Promise<TextPos | null>;
  /** Space で再生を操作している途中（この間の入力では再生を止めない）。 */
  spaceHeld: RefObject<boolean>;
}) {
  const hasAudio = Boolean(session.document?.audio);
  const playing = session.playback?.mode === "playing";

  /** その発話の先頭から再生する（ループのしかたはそのまま。A-B の外の発話なら、A-B をやめる）。 */
  const playFromSegment = async (segmentId: string | null) => {
    const segment = segments.find((s) => s.id === segmentId) ?? segments[0];
    if (!segment || !hasAudio) return;
    const loop = await session.run({ type: "SetLoopSegment", segmentId: segment.id });
    if (loop.status === "rejected") return;
    const p = session.playback;
    if (p?.loopMode === "range" && hasLoopPoints(p) && (segment.start < p.loopA! || segment.start >= p.loopB!)) {
      await session.run({ type: "SetLoop", mode: "off" });
    }
    await session.run({ type: "Seek", position: segment.start });
    if (session.playback?.mode !== "playing") {
      await session.run({ type: "SetPlaybackMode", mode: "playing" });
    }
  };

  /** 一時停止（位置はコアが保つ。再開は少し戻して続ける）。 */
  const stopPlayback = () => {
    void session.run({ type: "SetPlaybackMode", mode: "paused" });
  };
  /** A-B ループのとき、次に鳴らす位置が A-B の外なら A にする。 */
  const cueInRange = async () => {
    const p = session.playback;
    if (p?.loopMode !== "range" || !hasLoopPoints(p)) return;
    if (p.cue !== null && p.cue >= p.loopA! && p.cue < p.loopB!) return;
    await session.run({ type: "Seek", position: p.loopA! });
  };
  /** 再生・再開: 一時停止の位置（少し戻す）、無ければキャレットの発話の先頭から。 */
  const resumePlayback = async (segmentId: string | null) => {
    if (!hasAudio) return;
    const before = session.playback;
    const caret = segmentId ?? segments[0]?.id ?? null;
    // タイムラインなどで、カーソルのセグメントの外へ頭出ししていたら、そのセグメントをくり返す。
    const sought =
      before?.loopMode === "segment" && before.cue !== null ? segmentAt(segments, before.cue) : null;
    const id = sought ?? caret;
    if (id && before?.segmentId !== id) {
      const moved = await session.run({ type: "SetLoopSegment", segmentId: id });
      if (moved.status === "rejected") return;
    }
    await cueInRange();
    const cue = before?.mode === "paused" && before.segmentId === id ? before.cue : null;
    const back = getUiPrefs().assist.rewindSec * (session.document?.audio?.sampleRate ?? 16_000);
    if (cue !== null && back > 0) {
      await session.run({ type: "Seek", position: Math.max(0, Math.round(cue - back)) });
    }
    const result = await session.run({ type: "SetPlaybackMode", mode: "playing" });
    if (result.status === "rejected") session.notify(result.message);
  };
  /** カーソル位置の音から鳴らす。`segment` なら 2 周目からは発話の先頭からくり返す。 */
  const playFromCaret = async (loopMode: LoopMode) => {
    if (!hasAudio) return;
    const segmentId = activeSegmentId ?? segments[0]?.id;
    const at = (await caretPosition()) ?? (segmentId ? { segmentId, offset: 0 } : null);
    if (!at) return;
    const result = await session.run({ type: "PlayFromText", at, loopMode });
    if (result.status === "rejected") session.notify(result.message);
  };
  /** Space: 選んだ範囲があれば A-B を、無ければカーソル位置からその発話をくり返す（タイムライン編集なら続けて鳴らす）/ 止める。 */
  const toggleLoopFromCaret = async () => {
    if (playing) return stopPlayback();
    if (!hasAudio) return;
    const start = timelineStart();
    if (start !== null && !timelineRanged()) return playOn(Math.round(start));
    const selection = await loopSelection();
    if (selection === "none") return playFromCaret("segment");
    if (selection !== "placed") return resumePlayback(activeSegmentId);
    const result = await session.run({ type: "SetPlaybackMode", mode: "playing" });
    if (result.status === "rejected") session.notify(result.message);
  };
  /** `position` から、くり返さずに鳴らす。 */
  const playOn = async (position: number) => {
    if (!hasAudio) return;
    await session.run({ type: "SetLoop", mode: "off" });
    await session.run({ type: "Seek", position });
    const result = await session.run({ type: "SetPlaybackMode", mode: "playing" });
    if (result.status === "rejected") session.notify(result.message);
  };
  /** Space+Enter: カーソル位置から続けて鳴らす / 止める。くり返している間なら、そのまま先へ続ける。 */
  const togglePlayFromCaret = () => {
    const start = timelineStart();
    if (!playing && start !== null) void playOn(Math.round(start));
    else if (!playing) void playFromCaret("off");
    else if (session.playback?.loopMode === "off") stopPlayback();
    else void session.run({ type: "SetLoop", mode: "off" });
  };
  const togglePlay = (segmentId: string | null = activeSegmentId) => {
    if (playing) stopPlayback();
    else void resumePlayback(segmentId);
  };
  /** 今の位置: 再生中はストリーム、止まっていれば頭出しの位置かキャレットの発話。 */
  const currentPosition = (edge: "start" | "end" = "start") => {
    const p = session.playback;
    if (p?.mode === "playing") return stream.get().playbackPosition;
    if (p?.cue !== null && p?.cue !== undefined) return p.cue;
    const segment = segments.find((s) => s.id === activeSegmentId);
    return segment ? segment[edge] : stream.get().playbackPosition;
  };
  /** その位置へ移る。セグメントをくり返している間なら、そのセグメントのくり返しに移る。 */
  const seekTo = async (position: number) => {
    const p = session.playback;
    const segmentId = p?.loopMode === "segment" ? segmentAt(segments, position) : null;
    if (playing && segmentId && segmentId !== p?.segmentId) {
      await session.run({ type: "SetLoopSegment", segmentId });
    }
    await session.run({ type: "Seek", position });
  };
  const seekBy = (seconds: number) => {
    const total = session.document?.audio?.totalSamples ?? 0;
    const rate = session.document?.audio?.sampleRate ?? 16_000;
    const position = Math.max(0, Math.min(total, Math.round(currentPosition() + seconds * rate)));
    void session.run({ type: "Seek", position });
  };
  /** A・B を置く。もう一方と前後が逆になるなら、もう一方を消す。両方そろったら A-B ループにする。 */
  const setLoopPoint = async (point: "a" | "b") => {
    if (!hasAudio) return;
    const p = session.playback;
    const at = Math.round(currentPosition(point === "a" ? "start" : "end"));
    let a = p?.loopA ?? null;
    let b = p?.loopB ?? null;
    if (point === "a") {
      a = at;
      if (b !== null && b <= a) b = null;
    } else {
      b = at;
      if (a !== null && a >= b) a = null;
    }
    const result = await session.run({ type: "SetLoopPoints", a, b });
    if (result.status === "rejected") return session.notify(result.message);
    if (a !== null && b !== null) {
      await session.run({ type: "SetLoop", mode: "range" });
      session.notify(tr("usePlaybackCommands.setLoopPointNotify"));
    }
  };
  const toggleSlowPlayback = () => {
    const slow = getUiPrefs().assist.slowRate;
    const current = session.playback?.rate ?? 1;
    const next = Math.abs(current - slow) < 0.01 ? 1 : slow;
    void session.run({ type: "SetRate", rate: next });
    session.notify(next === 1 ? tr("usePlaybackCommands.toggleSlowPlaybackNotify") : tr("usePlaybackCommands.toggleSlowPlaybackNotify2", { next }));
  };
  const stepRate = (step: -1 | 1) => {
    const next = Number(((session.playback?.rate ?? 1) + step * RATE_STEP).toFixed(1));
    void session.run({ type: "SetRate", rate: Math.min(RATE_MAX, Math.max(RATE_MIN, next)) });
  };
  const stepVolume = (step: -1 | 1) => {
    const next = (Math.round(((session.playback?.volume ?? 1) * 100) / VOLUME_STEP_PERCENT) + step) * VOLUME_STEP_PERCENT / 100;
    void session.run({ type: "SetVolume", volume: Math.min(1, Math.max(0, next)) });
  };
  // 設定（「編集と再生」）で選んだときだけ、打ち込むあいだ再生を止める。
  const playingRef = useRef(playing);
  playingRef.current = playing;
  const stopPlaybackRef = useRef(stopPlayback);
  stopPlaybackRef.current = stopPlayback;
  useEffect(() => {
    const onBeforeInput = (event: Event) => {
      if (spaceHeld.current || !playingRef.current || !getUiPrefs().assist.pauseOnTyping) return;
      const target = event.target as Element | null;
      if (!target?.closest?.("[data-segment-text]")) return;
      stopPlaybackRef.current();
    };
    window.addEventListener("beforeinput", onBeforeInput, true);
    window.addEventListener("compositionstart", onBeforeInput, true);
    return () => {
      window.removeEventListener("beforeinput", onBeforeInput, true);
      window.removeEventListener("compositionstart", onBeforeInput, true);
    };
  }, [spaceHeld]);

  const cycleLoopMode = () => {
    const next = nextLoopMode(session.playback?.loopMode ?? "off", hasLoopPoints(session.playback));
    void session.run({ type: "SetLoop", mode: next }).then((result) => {
      if (result.status === "rejected") session.notify(result.message);
    });
  };

  return {
    playing,
    playFromSegment,
    toggleLoopFromCaret,
    togglePlayFromCaret,
    togglePlay,
    loopMode: session.playback?.loopMode ?? "off",
    seekTo,
    seekBy,
    setLoopPoint,
    toggleSlowPlayback,
    stepRate,
    stepVolume,
    cycleLoopMode,
  };
}
