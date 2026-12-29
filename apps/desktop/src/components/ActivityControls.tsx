import type { Command, CommandResult, StatusView } from "@desktop-asr/contract";
import { Captions, CircleStop, Pause, Play, Square } from "lucide-react";
import { useContext } from "react";
import { formatShort } from "../app/format.ts";
import type { ShortcutAction } from "../app/keyboardShortcuts.ts";
import { ShortcutBindingsContext, withShortcut } from "../app/shortcutHints.tsx";
import { useStreamValue, type StreamStore } from "../app/useStreamVisuals.ts";
import { IconButton } from "./IconButton.tsx";
import styles from "./ActivityControls.module.css";

function RecordedTime({ store, rate }: { store: StreamStore; rate: number }) {
  return <>{useStreamValue(store, (v) => formatShort(v.capturedUntil, rate))}</>;
}

export interface ActivityControlsProps {
  store: StreamStore;
  sampleRate: number;
  /** 録音中（一時停止中も含む）。 */
  recording: boolean;
  paused: boolean;
  /** マイクを開き直していて、まだ再開できない。 */
  waitingDevice: boolean;
  asr: StatusView["asr"] | undefined;
  /** 文字起こしを始められる音声がある（続きからなら `resume`）。 */
  start: "new" | "resume" | null;
  run: (command: Command) => Promise<CommandResult>;
  onAction: (action: ShortcutAction) => void;
}

/** 録音・文字起こしの操作のうち、今出すものがあるか。 */
export function hasActivity(props: Pick<ActivityControlsProps, "recording" | "asr" | "start">): boolean {
  return props.recording || Boolean(props.asr?.jobId) || props.start !== null;
}

/** 動いている録音と文字起こしの状態と止めるボタン、まだ文字にしていない音声の文字起こしの開始。再生バーの中に出す。 */
export function ActivityControls(props: ActivityControlsProps) {
  const { recording, paused, asr, run, onAction } = props;
  const bindings = useContext(ShortcutBindingsContext);
  const jobId = asr?.jobId;
  const stopping = asr?.state === "cancelling";
  return (
    <>
      {recording && (
        <div className={styles.recording} role="group" aria-label="録音">
          <span className={styles.state} data-paused={paused || undefined}>
            <span className={styles.dot} aria-hidden="true" />
            <span className={styles.label}>{paused ? "休止中" : "録音中"}</span>
            <span className={styles.time}>
              <RecordedTime store={props.store} rate={props.sampleRate} />
            </span>
          </span>
          <IconButton
            icon={paused ? Play : Pause}
            text={paused ? "再開" : "休止"}
            label={withShortcut(paused ? "録音を再開する" : "録音を一時停止する", bindings, "pauseRecording")}
            tip={
              paused
                ? "同じ文書に、続きから録音します。"
                : "録音を休みます。再開すると、同じ文書に続けて録れます。"
            }
            tone="recording"
            disabled={paused && props.waitingDevice}
            onClick={() => onAction("pauseRecording")}
          />
          <IconButton
            icon={Square}
            text="停止"
            className={styles.stop}
            label={withShortcut("録音を止める", bindings, "toggleRecording")}
            tip="録音を終えるかを確かめます。次の録音は新しい文書になるので、続けて録るときは「休止」を使います。"
            tone="recording"
            onClick={() => onAction("toggleRecording")}
          />
        </div>
      )}
      {jobId && (
        <IconButton
          icon={CircleStop}
          text="文字起こしを停止"
          className={styles.job}
          label={
            stopping
              ? "文字起こしを停止しています"
              : withShortcut("文字起こしを停止する", bindings, "stopRecognition")
          }
          tip="ここまでの文字は残ります。後で続きから始められます。"
          disabled={stopping}
          onClick={() => void run({ type: "CancelJob", jobId })}
        />
      )}
      {props.start && !recording && !jobId && (
        <IconButton
          icon={Captions}
          text={props.start === "resume" ? "続きから文字起こし" : "文字起こし"}
          className={styles.job}
          label={withShortcut(
            props.start === "resume" ? "続きから文字起こしする" : "文字起こしを始める",
            bindings,
            "startRecognition",
          )}
          tip="この音声を聞き取り、話した内容を文字にします。"
          onClick={() => onAction("startRecognition")}
        />
      )}
    </>
  );
}
