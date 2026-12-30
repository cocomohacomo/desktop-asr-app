import { AppWindow, Mic, MonitorSpeaker, Pause, Play, Square, X, Users } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Backend } from "../backend/index.ts";
import { formatShort } from "../app/format.ts";
import { useDocumentSession } from "../app/useDocumentSession.ts";
import { useStreamStore, useStreamValue } from "../app/useStreamVisuals.ts";
import { loadPartialRate } from "../app/typewriter.ts";
import { useTextReveal } from "../app/useTextReveal.ts";
import { confirmedLines, recordingActive, recordingWord } from "../app/windowStatus.ts";
import { activeSource } from "./RecordingSourcePicker.tsx";
import styles from "./RecorderWidget.module.css";
import { tr } from "../i18n.ts";

export interface RecorderWidgetProps {
  backend: Backend;
}

const SOURCES = {
  meeting: [Users, tr("recorderWidget.sourcesMeeting")],
  mic: [Mic, tr("common.microphone")],
  loopback: [MonitorSpeaker, tr("common.pcAudio")],
} as const;

const lineHost = (id: string) => window.document.getElementById(`line-${id}`);

/**
 * 録音のミニウィンドウ（常に手前の、枠の無い小窓）。録音・停止、録音時間、確定した文を 3 行見せ、
 * 前の文はスクロールで読める。録音中は閉じられない。
 * 主のウィンドウとは別に購読する（同じコアの状態が届く）。
 */
export function RecorderWidget({ backend }: RecorderWidgetProps) {
  const session = useDocumentSession(backend);
  const stream = useStreamStore(backend);
  const capturedUntil = useStreamValue(stream, (v) => v.capturedUntil);
  const [error, setError] = useState<string | null>(null);
  /** 録音を終えてよいかを聞いている（その間も録音は続く）。 */
  const [confirming, setConfirming] = useState(false);
  const linesRef = useRef<HTMLDivElement>(null);
  // 末尾を見ている間だけ、新しい文へ送る（前の文を読み返しているときは動かさない）。
  const atEnd = useRef(true);
  /** 自分で送っている途中（途中の位置を、利用者のスクロールと取り違えない）。 */
  const sending = useRef(false);
  const revealing = useRef(false);
  const [textRate] = useState(loadPartialRate);

  useEffect(() => {
    // 音源（Web会議 / マイク / PC の音）の表示に使う。
    void backend.invoke({ type: "RequestInputDevices" });
  }, [backend]);

  const state = session.status?.recording.state ?? "idle";
  const paused = state === "paused";
  // 一時停止中も録音の扱い（ボタンは「止める」）。
  const recording = state === "recording" || paused;
  const busy = state === "starting" || state === "stopping";
  // マイクを失って開き直している間は再開できない（開けたら音で自動再開）。
  const waitingDevice =
    session.status?.recording.autoResume === "waitingForDevice";
  const active = recordingActive(state);
  const rate = session.document?.audio?.sampleRate ?? 16_000;
  const source = activeSource(session.inputDevices);
  const [SourceIcon, sourceName] = SOURCES[source.kind];
  const lines = useMemo(() => confirmedLines(session.document), [session.document]);
  const readOnly = Boolean(session.project?.readOnly);

  /** 末尾を見ている間、出している文字（`tip`）か末尾が見えるところまで滑らかに送る。 */
  const follow = (tip: Range | null) => {
    revealing.current = tip !== null;
    const el = linesRef.current;
    if (!el || !atEnd.current) return;
    const by = tip
      ? tip.getBoundingClientRect().bottom - el.getBoundingClientRect().bottom + 2
      : el.scrollHeight - el.clientHeight - el.scrollTop;
    if (by < 1) return;
    sending.current = true;
    el.scrollTo({ top: el.scrollTop + by, behavior: "smooth" });
  };
  useTextReveal({
    document: session.document,
    active,
    rate: textRate,
    hostOf: lineHost,
    onTip: follow,
  });
  useLayoutEffect(() => {
    // 前の文書で送っていた途中なら止める（残すと、次の文が届いたとたんに末尾へ飛ぶ）。
    if (lines.length === 0) linesRef.current?.scrollTo?.({ top: 0, behavior: "instant" });
    if (!revealing.current) follow(null);
  }, [lines, error]);

  const report = (result: Awaited<ReturnType<typeof session.run>>) => {
    if (result.status !== "rejected") return false;
    setError(result.message);
    // 保存の確認など、本体の画面で決めることがある。
    void backend.showMainWindow?.();
    return true;
  };

  useEffect(() => {
    if (!recording) setConfirming(false);
  }, [recording]);

  const stop = () => {
    setConfirming(false);
    void session.run({ type: "StopRecording" }).then(report);
  };

  const toggle = () => {
    setError(null);
    if (recording) {
      setConfirming((v) => !v);
      return;
    }
    void (async () => {
      // 内容のある文書なら新しい文書にしてから録音する（未保存なら本体で確認する）。
      if ((session.document?.segments.length ?? 0) > 0) {
        if (report(await session.run({ type: "NewProject" }))) return;
      }
      report(await session.run({ type: "StartRecording" }));
    })();
  };

  const togglePause = () => {
    setError(null);
    setConfirming(false);
    void session
      .run({ type: paused ? "ResumeRecording" : "PauseRecording" })
      .then(report);
  };

  return (
    <div
      className={[styles.widget, active ? styles.active : ""].join(" ")}
      data-state={state}
    >
      <div
        className={styles.row}
        // 枠と題名が無いので、この段をつかんで窓を動かす。
        onPointerDown={(e) => {
          if (e.button !== 0 || (e.target as Element).closest("button")) return;
          void backend.dragRecorderWindow?.();
        }}
      >
        <button
          type="button"
          className={[styles.record, recording ? styles.stop : ""].join(" ")}
          onClick={toggle}
          disabled={busy || (!recording && readOnly)}
          aria-label={recording ? tr("recorderWidget.buttonLabel") : tr("recorderWidget.buttonLabel2")}
          title={recording ? tr("recorderWidget.buttonLabel") : tr("recorderWidget.buttonLabel2")}
        >
          {recording ? <Square size={16} fill="currentColor" /> : <Mic size={18} />}
        </button>
        {recording && (
          <button
            type="button"
            className={styles.icon}
            onClick={togglePause}
            disabled={busy || (paused && waitingDevice)}
            aria-pressed={paused}
            aria-label={paused ? tr("recorderWidget.buttonLabel3") : tr("recorderWidget.buttonLabel4")}
            title={paused ? tr("recorderWidget.buttonLabel3") : tr("recorderWidget.buttonLabel4")}
          >
            {paused ? <Play size={16} /> : <Pause size={16} />}
          </button>
        )}
        <div className={styles.meta}>
          <span className={styles.time} aria-label={tr("recorderWidget.label")}>
            {formatShort(capturedUntil, rate)}
          </span>
          <span className={styles.state}>
            {state === "recording" && <span className={styles.dot} aria-hidden="true" />}
            {recordingWord(state)}
            <span className={styles.source}>
              <SourceIcon size={12} aria-hidden="true" />
              {sourceName}
            </span>
          </span>
        </div>
        {backend.showMainWindow && (
          <button
            type="button"
            className={styles.icon}
            onClick={() => void backend.showMainWindow?.()}
            aria-label={tr("recorderWidget.buttonLabel5")}
            title={tr("recorderWidget.buttonLabel5")}
          >
            <AppWindow size={16} />
          </button>
        )}
        {!active && backend.closeRecorderWindow && (
          <button
            type="button"
            className={styles.icon}
            onClick={() => void backend.closeRecorderWindow?.()}
            aria-label={tr("recorderWidget.buttonLabel6")}
            title={tr("recorderWidget.buttonLabel6")}
          >
            <X size={16} />
          </button>
        )}
      </div>
      {confirming && (
        <div
          className={styles.confirm}
          role="alertdialog"
          aria-label={tr("recorderWidget.label2")}
          onKeyDown={(e) => {
            if (e.key === "Escape") setConfirming(false);
          }}
        >
          <p>{tr("recorderWidget.text")}</p>
          <div>
            <button type="button" onClick={() => setConfirming(false)}>
              {tr("recorderWidget.text2")}
            </button>
            {!paused && (
              <button type="button" onClick={togglePause}>
                {tr("recorderWidget.text3")}
              </button>
            )}
            <button type="button" className={styles.finish} autoFocus onClick={stop}>
              {tr("common.finish")}
            </button>
          </div>
        </div>
      )}
      <div
        ref={linesRef}
        hidden={confirming}
        className={styles.lines}
        role="log"
        aria-label={tr("recorderWidget.label3")}
        tabIndex={0}
        onScroll={(e) => {
          const el = e.currentTarget;
          const end = el.scrollHeight - el.scrollTop - el.clientHeight < 8;
          if (end) sending.current = false;
          if (!sending.current) atEnd.current = end;
        }}
        onWheel={() => {
          sending.current = false;
        }}
        onPointerDown={() => {
          sending.current = false;
        }}
        onKeyDown={() => {
          sending.current = false;
        }}
      >
        {error ? (
          <p className={styles.error} role="alert">
            {error}
          </p>
        ) : lines.length > 0 ? (
          lines.map((line) => <p key={line.id} id={`line-${line.id}`}>{line.text}</p>)
        ) : (
          <p className={styles.empty}>
            {active
              ? tr("recorderWidget.text4")
              : tr("recorderWidget.text5")}
          </p>
        )}
      </div>
    </div>
  );
}
