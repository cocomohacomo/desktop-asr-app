import type { Command, CommandResult, StatusView } from "@desktop-asr/contract";
import { Captions, CircleStop, Pause, Play, Square } from "lucide-react";
import { useContext } from "react";
import { formatShort } from "../app/format.ts";
import type { ShortcutAction } from "../app/keyboardShortcuts.ts";
import { ShortcutBindingsContext, withShortcut } from "../app/shortcutHints.tsx";
import { useStreamValue, type StreamStore } from "../app/useStreamVisuals.ts";
import { IconButton } from "./IconButton.tsx";
import styles from "./ActivityControls.module.css";
import { tr } from "../i18n.ts";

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
        <div className={styles.recording} role="group" aria-label={tr("common.recording")}>
          <span className={styles.state} data-paused={paused || undefined}>
            <span className={styles.dot} aria-hidden="true" />
            <span className={styles.label}>{paused ? tr("activityControls.text") : tr("common.recordingNow")}</span>
            <span className={styles.time}>
              <RecordedTime store={props.store} rate={props.sampleRate} />
            </span>
          </span>
          <IconButton
            icon={paused ? Play : Pause}
            text={paused ? tr("common.resume") : tr("activityControls.text2")}
            label={withShortcut(paused ? tr("activityControls.withShortcut") : tr("activityControls.withShortcut2"), bindings, "pauseRecording")}
            tip={
              paused
                ? tr("activityControls.tip")
                : tr("activityControls.tip2")
            }
            tone="recording"
            disabled={paused && props.waitingDevice}
            onClick={() => onAction("pauseRecording")}
          />
          <IconButton
            icon={Square}
            text={tr("common.stop")}
            className={styles.stop}
            label={withShortcut(tr("activityControls.withShortcut3"), bindings, "toggleRecording")}
            tip={tr("activityControls.tip3")}
            tone="recording"
            onClick={() => onAction("toggleRecording")}
          />
        </div>
      )}
      {jobId && (
        <IconButton
          icon={CircleStop}
          text={tr("activityControls.text3")}
          className={styles.job}
          label={
            stopping
              ? tr("activityControls.label")
              : withShortcut(tr("activityControls.withShortcut4"), bindings, "stopRecognition")
          }
          tip={tr("activityControls.tip4")}
          disabled={stopping}
          onClick={() => void run({ type: "CancelJob", jobId })}
        />
      )}
      {props.start && !recording && !jobId && (
        <IconButton
          icon={Captions}
          text={props.start === "resume" ? tr("activityControls.text4") : tr("common.transcription")}
          className={styles.job}
          label={withShortcut(
            props.start === "resume" ? tr("activityControls.withShortcut5") : tr("activityControls.withShortcut6"),
            bindings,
            "startRecognition",
          )}
          tip={tr("activityControls.tip5")}
          onClick={() => onAction("startRecognition")}
        />
      )}
    </>
  );
}
