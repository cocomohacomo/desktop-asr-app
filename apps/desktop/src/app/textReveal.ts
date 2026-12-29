/**
 * 確定した本文の文字送り（UX-15）。本文の DOM は変えず、まだ出していない文字を CSS Custom Highlight で
 * 透明にし、先頭から順に濃くする。文書・キャレット・選択・検索・コピー・行の高さは初めから全文のまま。
 * React を通さないので、発話の数が増えても描き直しは増えない。
 */
import type { DocumentView, SegmentView } from "@desktop-asr/contract";
import { hostTexts } from "./bodyCaret.ts";
import { SEGMENT_TEXT_ATTR } from "./documentSelection.ts";
import { flowSpeed } from "./typewriter.ts";

/** 送る途中の発話。`shown` は出した文字数（端数あり）で、`total` + 縁の長さまで進む。 */
export interface RevealItem {
  id: string;
  total: number;
  shown: number;
}

/** 薄い順の縁。先端から 2 文字ずつ、`reveal-1` がいちばん薄い。 */
const FADE_STEPS = ["reveal-1", "reveal-2", "reveal-3"] as const;
const FADE_CHARS = 2;
export const FADE_LENGTH = FADE_STEPS.length * FADE_CHARS;
const HIDDEN = "reveal-hidden";
/** これより多くは同時に送らない（古いものからすぐ全部出す）。 */
const MAX_ITEMS = 40;
/** 描き直す間隔（ミリ秒）。録音中の描画を増やしすぎない。 */
const FRAME_MS = 30;
/** 画面が止まっていた（隠れていた）とみなす間隔。溜まった分はすぐ全部出す。 */
const STALLED_MS = 1000;

/**
 * 認識が足した発話。前の発話がそのまま残り、新しい発話だけが増えたときに返す（分割・結合・元に戻すなどの
 * 編集や、別の文書では空）。
 */
export function addedSegments(before: DocumentView | null, after: DocumentView | null): SegmentView[] {
  if (!before || !after || after.segments.length <= before.segments.length) return [];
  const added: SegmentView[] = [];
  let at = 0;
  for (const segment of after.segments) {
    if (segment === before.segments[at]) at += 1;
    else added.push(segment);
  }
  return at === before.segments.length ? added : [];
}

/** 途中の文字として出ていた長さ。同時に話していれば、先頭がいちばん長く一致するものを使う。 */
export function alreadyShown(text: string, partials: readonly string[]): number {
  const common = (other: string) => {
    let n = 0;
    while (n < text.length && n < other.length && text[n] === other[n]) n += 1;
    return n;
  };
  const best = [...partials].sort((a, b) => common(b) - common(a) || b.length - a.length)[0] ?? "";
  return Math.min(best.length, text.length);
}

/** `elapsedMs` 進める。先に届いた発話から順に出し、出し終えたものを除いて返す。 */
export function advance(items: readonly RevealItem[], elapsedMs: number, rate: number): RevealItem[] {
  const left = (item: RevealItem) => item.total + FADE_LENGTH - item.shown;
  const backlog = items.reduce((sum, item) => sum + left(item), 0);
  let budget = (elapsedMs / 1000) * flowSpeed(backlog, rate);
  const next: RevealItem[] = [];
  for (const item of items) {
    const step = Math.min(budget, left(item));
    budget -= step;
    if (step < left(item)) next.push({ ...item, shown: item.shown + step });
  }
  return next;
}

/** 発話の文字を、隠す範囲と縁の範囲（薄い順）に分ける。端は文字の番号（UTF-16）。 */
export function revealSpans(item: RevealItem): { name: string; from: number; to: number }[] {
  const tip = Math.floor(item.shown);
  const clip = (n: number) => Math.min(item.total, Math.max(0, n));
  return [
    { name: HIDDEN, from: clip(tip), to: item.total },
    ...FADE_STEPS.map((name, i) => ({
      name,
      from: clip(tip - (i + 1) * FADE_CHARS),
      to: clip(tip - i * FADE_CHARS),
    })),
  ].filter((span) => span.to > span.from);
}

type Registry = {
  highlights: { set(name: string, value: unknown): void; delete(name: string): boolean };
  Highlight: new (...ranges: Range[]) => unknown;
};

function rangeIn(texts: readonly Text[], from: number, to: number): Range | null {
  const range = window.document.createRange();
  let at = 0;
  let started = false;
  for (const node of texts) {
    const end = at + node.length;
    if (!started && from < end) {
      range.setStart(node, from - at);
      started = true;
    }
    if (started && to <= end) {
      range.setEnd(node, to - at);
      return range;
    }
    at = end;
  }
  return null;
}

const progress = (items: readonly RevealItem[]) =>
  items.map((item) => `${item.id}:${Math.floor(item.shown)}`).join();

/** 本文の発話の文字の要素。 */
export const segmentHost = (id: string): HTMLElement | null =>
  window.document.getElementById(`segment-${id}`)?.querySelector<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`) ?? null;

/** 本文の文字送りの進行役。`registry` が無い（対応していない画面）なら何もしない。 */
export function createReveal(
  registry: Registry | null,
  hostOf: (id: string) => HTMLElement | null = segmentHost,
  /** 描くたびに、いま出している文字の範囲を知らせる。出し終えたら null。 */
  onTip?: (tip: Range | null) => void,
) {
  let items: RevealItem[] = [];
  let rate = 0;
  let frame = 0;
  let last = 0;

  const paint = () => {
    const ranges = new Map<string, Range[]>();
    items = items.filter((item) => {
      const host = hostOf(item.id);
      // 消えた・キャレットを置いた発話は、すぐ全部出す。
      if (!host || host.contains(window.document.activeElement)) return false;
      const texts = hostTexts(host);
      // 正文化などで本文が変わることがあるので、長さは毎回数え直す。
      item.total = texts.reduce((sum, node) => sum + node.length, 0);
      for (const { name, from, to } of revealSpans(item)) {
        const range = rangeIn(texts, from, to);
        if (range) ranges.set(name, [...(ranges.get(name) ?? []), range]);
      }
      return true;
    });
    if (onTip) {
      const [first] = items;
      const texts = hostTexts((first && hostOf(first.id)) ?? window.document.createElement("p"));
      const at = first ? Math.max(0, Math.min(first.total - 1, Math.floor(first.shown))) : 0;
      onTip(rangeIn(texts, at, at + 1));
    }
    for (const name of [HIDDEN, ...FADE_STEPS]) {
      const list = ranges.get(name);
      if (list) registry?.highlights.set(name, new registry.Highlight(...list));
      else registry?.highlights.delete(name);
    }
  };
  const tick = (now: number) => {
    frame = 0;
    const elapsed = now - last;
    if (elapsed >= FRAME_MS) {
      last = now;
      const before = progress(items);
      items = elapsed > STALLED_MS ? [] : advance(items, elapsed, rate);
      // 1 文字も進んでいなければ塗り直さない。
      if (progress(items) !== before) paint();
    }
    if (items.length > 0) frame = requestAnimationFrame(tick);
  };
  const finish = () => {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    if (items.length === 0) return;
    items = [];
    paint();
  };

  return {
    /** 足された発話を送りはじめる。描画の前（layout effect）に呼ぶ。 */
    add(segments: readonly SegmentView[], partials: readonly string[], nextRate: number) {
      if (!registry || nextRate <= 0 || window.document.hidden) return;
      rate = nextRate;
      items = [
        ...items,
        ...segments.map(({ id, text }) => ({
          id,
          total: text.length,
          shown: partials.length > 0 ? alreadyShown(text, partials) + FADE_LENGTH : 0,
        })),
      ].slice(-MAX_ITEMS);
      paint();
      if (!frame && items.length > 0) {
        last = performance.now();
        frame = requestAnimationFrame(tick);
      }
    },
    /** 残りをすぐ全部出す。 */
    finish,
  };
}
