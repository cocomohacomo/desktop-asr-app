// 主のウィンドウ: タスクバーの状態表示（録音中・バッチの進み具合）と、バッチ完了の通知。
import type { BatchView, StatusView } from "@desktop-asr/contract";
import { useEffect, useRef } from "react";
import type { Backend } from "../backend/index.ts";
import { batchFinishMessage, batchFinished, recordingActive, taskbarStatus } from "./windowStatus.ts";

export interface WindowStatusInput {
  status: StatusView | null;
  batch: BatchView | null;
  sampleRate: number;
  /** 画面の中の知らせ（OS の通知と一緒に出す）。 */
  notify: (message: string, level?: "info" | "warning" | "error") => void;
}

export function useWindowStatus(
  backend: Backend,
  { status, batch, sampleRate, notify }: WindowStatusInput,
): void {
  // 録音時間は高頻度ストリームから取り、題は 1 秒ごとにだけ変える。
  const captured = useRef(0);
  useEffect(() => {
    if (!backend.setTaskbarStatus) return undefined;
    return backend.subscribeStream((event) => {
      if (event.type === "RecordingHead") captured.current = event.capturedUntil;
    });
  }, [backend]);

  const lastSent = useRef<string | null>(null);
  const recording = status?.recording.state === "recording";
  useEffect(() => {
    const set = backend.setTaskbarStatus;
    if (!set) return undefined;
    const push = () => {
      const next = taskbarStatus(status, captured.current, sampleRate, batch);
      const key = JSON.stringify(next);
      if (key === lastSent.current) return;
      lastSent.current = key;
      void set(next).catch(() => {});
    };
    push();
    if (!recording) return undefined;
    const timer = window.setInterval(push, 1000);
    return () => window.clearInterval(timer);
  }, [backend, status, batch, sampleRate, recording]);

  // 閉じるときは題と進み具合を戻す。
  useEffect(
    () => () => {
      void backend.setTaskbarStatus?.({ label: null, progress: "none" }).catch(() => {});
    },
    [backend],
  );

  // 録音中（一時停止を含む）はミニウィンドウを出したままにする。始められずに終わる録音では出さない。
  const state = status?.recording.state ?? "idle";
  const showRecorder =
    state === "starting" ? null : recordingActive(state);
  useEffect(() => {
    if (showRecorder === null) return;
    void backend.keepRecorderWindow?.(showRecorder).catch(() => {});
  }, [backend, showRecorder]);

  const previousBatch = useRef<BatchView | null>(null);
  useEffect(() => {
    const finish = batchFinished(previousBatch.current, batch);
    previousBatch.current = batch;
    if (!finish) return;
    const message = batchFinishMessage(finish);
    notify(`${message.title}。${message.body.replace(/\n/g, " ")}`, message.level);
    void backend.notify?.(message.title, message.body).catch(() => {});
  }, [backend, batch, notify]);
}
