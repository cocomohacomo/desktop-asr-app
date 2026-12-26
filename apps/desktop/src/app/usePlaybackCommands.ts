import type { SegmentView } from "@desktop-asr/contract";
import { useEffect, useRef } from "react";
import { hasLoopPoints, nextLoopMode } from "./playbackMode.ts";
import { getUiPrefs } from "./uiPrefs.ts";
import type { DocumentSession } from "./useDocumentSession.ts";
import type { StreamStore } from "./useStreamVisuals.ts";

/** 再生・頭出し・ループの操作。 */
export function usePlaybackCommands({
  session,
  stream,
  segments,
  activeSegmentId,
}: {
  session: DocumentSession;
  stream: StreamStore;
  segments: readonly SegmentView[];
  activeSegmentId: string | null;
}) {
  const hasAudio = Boolean(session.document?.audio);
  const playing = session.playback?.mode === "playing";

  /** その発話の先頭から再生する（ループのしかたはそのまま）。 */
  const playFromSegment = async (segmentId: string | null) => {
    const segment = segments.find((s) => s.id === segmentId) ?? segments[0];
    if (!segment || !hasAudio) return;
    const loop = await session.run({ type: "SetLoopSegment", segmentId: segment.id });
    if (loop.status === "rejected") return;
    await session.run({ type: "Seek", position: segment.start });
    if (session.playback?.mode !== "playing") {
      await session.run({ type: "SetPlaybackMode", mode: "playing" });
    }
  };

  /** 一時停止（位置はコアが保つ。再開は少し戻して続ける）。 */
  const stopPlayback = () => {
    void session.run({ type: "SetPlaybackMode", mode: "paused" });
  };
  /** 再生・再開: 一時停止の位置（少し戻す）、無ければキャレットの発話の先頭から。 */
  const resumePlayback = async (segmentId: string | null) => {
    if (!hasAudio) return;
    const id = segmentId ?? segments[0]?.id ?? null;
    const before = session.playback;
    if (id && before?.segmentId !== id) {
      const moved = await session.run({ type: "SetLoopSegment", segmentId: id });
      if (moved.status === "rejected") return;
    }
    const cue = before?.mode === "paused" && before.segmentId === id ? before.cue : null;
    const back = getUiPrefs().assist.rewindSec * (session.document?.audio?.sampleRate ?? 16_000);
    if (cue !== null && back > 0) {
      await session.run({ type: "Seek", position: Math.max(0, Math.round(cue - back)) });
    }
    const result = await session.run({ type: "SetPlaybackMode", mode: "playing" });
    if (result.status === "rejected") session.notify(result.message);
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
      session.notify("A-B ループにしました");
    }
  };
  const toggleSlowPlayback = () => {
    const slow = getUiPrefs().assist.slowRate;
    const current = session.playback?.rate ?? 1;
    const next = Math.abs(current - slow) < 0.01 ? 1 : slow;
    void session.run({ type: "SetRate", rate: next });
    session.notify(next === 1 ? "等速で再生します" : `${next} 倍速で再生します`);
  };
  // 打ち込むあいだは再生を止める（設定「編集と再生」）。
  const playingRef = useRef(playing);
  playingRef.current = playing;
  const stopPlaybackRef = useRef(stopPlayback);
  stopPlaybackRef.current = stopPlayback;
  useEffect(() => {
    const onBeforeInput = (event: Event) => {
      if (!playingRef.current || !getUiPrefs().assist.pauseWhileTyping) return;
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
  }, []);

  const cycleLoopMode = () => {
    const next = nextLoopMode(session.playback?.loopMode ?? "off", hasLoopPoints(session.playback));
    void session.run({ type: "SetLoop", mode: next }).then((result) => {
      if (result.status === "rejected") session.notify(result.message);
    });
  };

  return {
    playing,
    playFromSegment,
    togglePlay,
    seekBy,
    setLoopPoint,
    toggleSlowPlayback,
    cycleLoopMode,
  };
}
