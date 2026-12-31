import type { SampleSpan, SegmentView } from "@desktop-asr/contract";
import { useEffect, useRef, useState } from "react";

/** 認識が終わってから、結果が文書に入るのを待つ長さ（ms）。 */
const RESULT_WAIT = 300;

interface Sent extends SampleSpan {
  id: number;
  /** 受け付けられた。 */
  accepted: boolean;
  /** 認識が始まったのを見た（この後に止まっていれば、もう終わっている）。 */
  started: boolean;
}

/**
 * 選んだ範囲を、頼まれた順に 1 つずつ認識へ出す。認識を待たずに次の範囲を選べるようにする。
 * 範囲は時刻なので、待つ間に本文が変わってもそのまま使える。
 */
export function useRangeQueue({
  segments,
  total,
  blocked,
  busy,
  onSend,
  onDone,
  onProblem,
}: {
  segments: readonly SegmentView[];
  /** 音声の長さ（変わったら、別の音声とみなす）。 */
  total: number;
  /** 認識に出せない理由（読み取り専用・録音中など）。 */
  blocked: string | null;
  /** ほかの認識か保存が動いている（終わるまで待つ）。 */
  busy: boolean;
  /** 拒否されたら理由を返す。 */
  onSend: (span: SampleSpan) => Promise<string | null>;
  /** 終わった。`segmentId` は範囲の最初の発話（文字が無ければ null）。 */
  onDone: (span: SampleSpan, segmentId: string | null) => void;
  onProblem: (message: string) => void;
}) {
  const [waiting, setWaiting] = useState<readonly SampleSpan[]>([]);
  const [sent, setSent] = useState<Sent | null>(null);
  // キーは描き直しより速く続くことがあるので、今の値は ref に持つ。
  const waitingRef = useRef(waiting);
  const count = useRef(0);
  const change = (next: readonly SampleSpan[]) => {
    waitingRef.current = next;
    setWaiting(next);
  };
  const latest = useRef({ segments, onSend, onDone, onProblem });
  latest.current = { segments, onSend, onDone, onProblem };

  useEffect(() => {
    change([]);
    setSent(null);
  }, [total]);

  const next = waiting[0];
  useEffect(() => {
    if (sent || !next || (busy && !blocked)) return;
    if (blocked) {
      change([]);
      latest.current.onProblem(blocked);
      return;
    }
    change(waitingRef.current.slice(1));
    count.current += 1;
    const own: Sent = { id: count.current, ...next, accepted: false, started: false };
    setSent(own);
    void latest.current.onSend(next).then((problem) => {
      if (problem) latest.current.onProblem(problem);
      setSent((now) => (now?.id !== own.id ? now : problem ? null : { ...now, accepted: true }));
    });
  }, [sent, next, busy, blocked]);

  const id = sent?.id;
  useEffect(() => {
    if (id !== undefined && busy) setSent((now) => now && { ...now, started: true });
  }, [id, busy]);

  useEffect(() => {
    if (!sent?.accepted || busy) return;
    const timer = window.setTimeout(() => {
      const made = latest.current.segments.find((s) => s.start < sent.end && sent.start < s.end);
      setSent(null);
      latest.current.onDone(sent, made?.id ?? null);
    }, RESULT_WAIT);
    return () => window.clearTimeout(timer);
  }, [sent, busy]);

  return {
    /** 順番を待っている範囲。 */
    waiting,
    /** 認識している範囲。 */
    running: sent,
    add: (span: SampleSpan) => {
      if (blocked) return onProblem(blocked);
      change([...waitingRef.current, { start: span.start, end: span.end }]);
    },
    /** 最後に頼んだものを取り消し、その範囲を返す。`running` なら、動いている認識も止める必要がある。 */
    takeBack: (): { span: SampleSpan; running: boolean } | null => {
      const last = waitingRef.current.at(-1);
      if (last) {
        change(waitingRef.current.slice(0, -1));
        return { span: last, running: false };
      }
      if (!sent) return null;
      setSent(null);
      // もう本文に入っている。文書を元に戻してもらう。
      if (sent.started && !busy) return null;
      return { span: sent, running: true };
    },
  };
}
