import type { Command, CommandResult, DocumentView, TextSpan } from "@desktop-asr/contract";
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

/**
 * 本文で範囲を選んだら、その範囲の A-B ループにする。選択が無くなっても A-B は残す。
 * 同じ選択には 1 度だけ行う（ループをやめた後に、描き直しで選択が戻っても入れ直さない）。
 */
export function useSelectionLoop({
  backend,
  document,
  enabled,
  playing,
  run,
}: {
  backend: Backend;
  document: DocumentView | null;
  enabled: boolean;
  playing: boolean;
  run: (command: Command) => Promise<CommandResult>;
}) {
  const applied = useRef("");
  const pressed = useRef(false);
  const timer = useRef(0);

  const evaluate = useRef(async () => {});
  evaluate.current = async () => {
    const page = window.document;
    if (!enabled || !document || pressed.current) return;
    // 検索の欄などで選んだ文字や、検索が示した一致では変えない。
    if (!page.activeElement?.closest("[data-transcript-body]")) return;
    const points = selectionPoints();
    const span = points && selectionSpan(document.segments, points.anchor, points.focus);
    if (!span) {
      applied.current = "";
      return;
    }
    const { start, end } = span;
    const key = `${start.segmentId}:${start.offset}-${end.segmentId}:${end.offset}`;
    // 打っている途中の文字は、文書に入ってから（下の効果で）位置を引く。
    if (key === applied.current || page.querySelector("[data-dirty]")) return;
    applied.current = key;
    if (isWholeText(document, span)) return;
    const times = await spanTimes(document, span, (at) => locateText(backend, at));
    if (!times || applied.current !== key) return;
    const placed = await run({ type: "SetLoopPoints", ...times });
    if (placed.status === "rejected") return;
    await run({ type: "SetLoop", mode: "range" });
    // 次の再生は、選んだ所の始めから。
    if (!playing) await run({ type: "Seek", position: times.a });
  };

  const schedule = useRef(() => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => void evaluate.current(), SETTLE_MS);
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
  useEffect(() => schedule.current(), [document]);
}
