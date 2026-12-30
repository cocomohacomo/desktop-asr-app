// 主のウィンドウ: タスクバーの状態表示（録音中・バッチの進み具合）と、バッチ完了の通知。
import { t } from "../locales/index.ts";
import type { BatchView, StatusView } from "@desktop-asr/contract";
import { useEffect, useRef } from "react";
import type { Backend } from "../backend/index.ts";
import { batchFinishMessage, batchFinished, recordingActive, taskbarStatus } from "./windowStatus.ts";

export interface WindowStatusInput {
  status: StatusView | null;
  batch: BatchView | null;
  sampleRate: number;
  playing: boolean;
  /** 画面の中の知らせ（OS の通知と一緒に出す）。 */
  notify: (message: string, level?: "info" | "warning" | "error") => void;
}

export function useWindowStatus(
  backend: Backend,
  { status, batch, sampleRate, playing, notify }: WindowStatusInput,
): void {
  const captured = useRef(0);
  const lastSent = useRef<string | null>(null);
  const push = useRef(() => {});
  push.current = () => {
    const next = taskbarStatus(status, captured.current, sampleRate, batch, playing);
    const key = JSON.stringify(next);
    if (key === lastSent.current) return;
    lastSent.current = key;
    void backend.setTaskbarStatus?.(next).catch(() => {});
  };
  // 録音時間は高頻度ストリームから取る。題は表示（秒）が変わったときだけ送る。
  // タイマーは、最小化したまま長くたつと間引かれるので使わない。
  useEffect(() => {
    if (!backend.setTaskbarStatus) return undefined;
    return backend.subscribeStream((event) => {
      if (event.type !== "RecordingHead") return;
      captured.current = event.capturedUntil;
      push.current();
    });
  }, [backend]);
  useEffect(() => push.current(), [backend, status, batch, sampleRate, playing]);

  // 閉じるときは題と進み具合を戻す。
  useEffect(
    () => () => {
      void backend.setTaskbarStatus?.({ label: null, minimizedLabel: t("useWindowStatus.minimizedLabel"), progress: "none" }).catch(() => {});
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
    notify(t("useWindowStatus.titleWithDetail", { title: message.title, replace: message.body.replace(/\n/g, " ") }), message.level);
    void backend.notify?.(message.title, message.body).catch(() => {});
  }, [backend, batch, notify]);
}
