import type { Command, CommandResult, DocumentView, PlaybackView, TextSpan } from "@desktop-asr/contract";
import { useEffect, useRef } from "react";
import type { Backend } from "../backend/index.ts";
import { locateText } from "./caretTime.ts";
import { selectionPoints, selectionSpan } from "./documentSelection.ts";
import { graphemes } from "./textOffsets.ts";

/** 選び終わったとみなすまでの時間（ms）。キーで少しずつ伸ばす間は待つ。 */
const SETTLE_MS = 250;

/** 本文の全体か（コピーなどのための「すべて選択」では、A-B にしない）。 */
export function isWholeText(document: DocumentView, { start, end }: TextSpan): boolean {
  const first = document.segments[0];
  const last = document.segments.at(-1);
  return (
    document.segments.length > 1 &&
    start.segmentId === first?.id &&
    start.offset === 0 &&
    end.segmentId === last?.id &&
    end.offset >= graphemes(last.text).length
  );
}

/** 選んだ文字の、音の始まりと終わり。分からなければ null。 */
export async function spanTimes(
  document: DocumentView,
  { start, end }: TextSpan,
  locate: (at: TextSpan["start"]) => Promise<number | null>,
): Promise<{ a: number; b: number } | null> {
  const from = document.segments.findIndex((s) => s.id === start.segmentId);
  const to = document.segments.findIndex((s) => s.id === end.segmentId);
  const last = document.segments[to];
  if (from < 0 || to < from || !last) return null;
  const covered = document.segments.slice(from, to + 1);
  const toEnd = end.offset >= graphemes(last.text).length;
  // 終わりは、選んだ文字の次の文字が鳴り始める所。発話の終わりまでなら、その発話の終わり。
  const [head, tail] = [await locate(start), toEnd ? last.end : await locate(end)];
  if (head === null || tail === null) return null;
  // 同じ時間に話している発話もあるので、間の発話の始まりと終わりも入れる。
  const a = Math.min(head, ...covered.slice(1).map((s) => s.start));
  const b = Math.max(tail, ...covered.slice(0, -1).map((s) => s.end));
  if (a < b) return { a, b };
  // 時刻の無い文字だけを選んだときは、その発話の全体にする。
  const whole = { a: covered[0]!.start, b: last.end };
  return whole.a < whole.b ? whole : null;
}

/** 再生を始めるときに、選んだ範囲をどう扱ったか。 */
export type SelectionLoop =
  /** 選んだ範囲を A-B にして、次に鳴らす位置をその始めにした。 */
  | "placed"
  /** 選んだ範囲は、もう A-B になっている（止めた所から続ける）。 */
  | "same"
  /** 選んだ範囲は無い。A・B を自分で決めた A-B がある。 */
  | "manual"
  /** 選んだ範囲も A-B も無い。 */
  | "none";

/**
 * くり返しの対象を、本文の選択に合わせる。
 *
 * - 範囲を選ぶと、その範囲の A-B にする。鳴らしている間は、選択が消えても始めた区間を続け、次の範囲を
 *   選ぶとそこへ移る。
 * - 選択の無い所にカーソルがあり、鳴らしていなければ、セグメントのくり返しに戻す。
 *
 * 同じ選択には 1 度だけ行う（くり返しをやめた後に、描き直しで選択が戻っても入れ直さない）。
 * `settle` は、Space で鳴らす直前に呼ぶ。選んですぐ押しても、選んだ範囲を鳴らすため。
 * `place` は、タイムライン編集で選んだ区間を A-B にする。
 */
export function useSelectionLoop({
  backend,
  document,
  enabled,
  playback,
  run,
}: {
  backend: Backend;
  document: DocumentView | null;
  enabled: boolean;
  playback: PlaybackView | null;
  run: (command: Command) => Promise<CommandResult>;
}): {
  settle: () => Promise<SelectionLoop>;
  place: (span: { a: number; b: number }) => Promise<SelectionLoop>;
} {
  const applied = useRef("");
  /** 選択から置いた A-B。自分で決めた A-B と見分ける。 */
  const placed = useRef<{ a: number; b: number } | null>(null);
  const pressed = useRef(false);
  const timer = useRef(0);
  const playing = playback?.mode === "playing";
  const latest = useRef(playback);
  latest.current = playback;

  const fromSelection = () => {
    const now = latest.current;
    return Boolean(
      now && placed.current && now.loopA === placed.current.a && now.loopB === placed.current.b,
    );
  };
  /** 選択から置いた A-B をやめ、カーソルのあるセグメントのくり返しに戻す。 */
  const release = async () => {
    if (!fromSelection()) return;
    placed.current = null;
    if (latest.current?.loopMode === "range") await run({ type: "SetLoop", mode: "segment" });
    await run({ type: "SetLoopPoints", a: null, b: null });
  };

  const evaluate = useRef(async (_starting: boolean): Promise<SelectionLoop> => "none");
  evaluate.current = async (starting) => {
    const page = window.document;
    const current = latest.current?.loopMode === "range" && !fromSelection() ? "manual" : "none";
    if (!enabled || !document || (pressed.current && !starting)) return current;
    // 検索の欄などで選んだ文字や、検索が示した一致では変えない。
    if (!page.activeElement?.closest("[data-transcript-body]")) return current;
    const points = selectionPoints();
    const span = points && selectionSpan(document.segments, points.anchor, points.focus);
    if (!span) {
      applied.current = "";
      if (points && !starting && latest.current?.mode !== "playing") await release();
      return current;
    }
    const { start, end } = span;
    const key = `${start.segmentId}:${start.offset}-${end.segmentId}:${end.offset}`;
    if (key === applied.current && (!starting || (latest.current?.loopMode === "range" && fromSelection()))) {
      return "same";
    }
    // 打っている途中の文字は、文書に入ってから（下の効果で）位置を引く。
    if (page.querySelector("[data-dirty]")) return current;
    applied.current = key;
    if (isWholeText(document, span)) return current;
    const times = await spanTimes(document, span, (at) => locateText(backend, at));
    if (!times || applied.current !== key) return current;
    const result = await run({ type: "SetLoopPoints", ...times });
    if (result.status === "rejected") return current;
    placed.current = times;
    // 置いている間に別の所を選んだら、くり返しと再生位置は後の選択に任せる。
    if (applied.current !== key) return current;
    await run({ type: "SetLoop", mode: "range" });
    // 次の再生は、選んだ所の始めから。
    if (latest.current?.mode !== "playing") await run({ type: "Seek", position: times.a });
    return "placed";
  };

  const schedule = useRef(() => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => void evaluate.current(false), SETTLE_MS);
  });
  useEffect(() => {
    const page = window.document;
    const later = schedule.current;
    const down = (event: PointerEvent) => {
      pressed.current = event.button === 0;
    };
    const up = () => {
      pressed.current = false;
      later();
    };
    page.addEventListener("selectionchange", later);
    window.addEventListener("pointerdown", down, true);
    window.addEventListener("pointerup", up, true);
    window.addEventListener("pointercancel", up, true);
    return () => {
      window.clearTimeout(timer.current);
      page.removeEventListener("selectionchange", later);
      window.removeEventListener("pointerdown", down, true);
      window.removeEventListener("pointerup", up, true);
      window.removeEventListener("pointercancel", up, true);
    };
  }, []);
  useEffect(() => schedule.current(), [document, playing]);

  return {
    settle: () => {
      window.clearTimeout(timer.current);
      return evaluate.current(true);
    },
    place: async ({ a, b }) => {
      const now = latest.current;
      if (now?.loopMode === "range" && fromSelection() && now.loopA === a && now.loopB === b) return "same";
      const result = await run({ type: "SetLoopPoints", a, b });
      if (result.status === "rejected") return "none";
      placed.current = { a, b };
      applied.current = "";
      await run({ type: "SetLoop", mode: "range" });
      await run({ type: "Seek", position: a });
      return "placed";
    },
  };
}
