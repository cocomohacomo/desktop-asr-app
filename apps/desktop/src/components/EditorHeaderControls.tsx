import type {
  Command,
  CommandResult,
  InputDevicesView,
  PlaybackView,
  StatusView,
} from "@desktop-asr/contract";
import { Mic, Pause, PictureInPicture2, Play, Square } from "lucide-react";
import { keysLabel, type Bindings } from "../app/keyboardShortcuts.ts";
import { IconButton } from "./IconButton.tsx";
import { PlaybackControls, withKey } from "./PlaybackControls.tsx";
import { RecognitionButton } from "./RecognitionButton.tsx";
import { activeSource } from "./RecordingSourcePicker.tsx";

/** ヘッダー中央の操作: 録音・文字起こし・再生。 */
export function EditorHeaderControls({
  recording,
  paused,
  waitingDevice,
  hasContent,
  hasAudio,
  readOnly,
  saving,
  asrRunning,
  recognitionDisabledReason,
  inputDevices,
  asr,
  playback,
  sampleRate,
  bindings,
  run,
  onStartRecording,
  onStopRecording,
  onOpenMiniWindow,
  onTogglePlay,
  onSeekBy,
  onSetPoint,
}: {
  /** 録音中（一時停止中も含む）。 */
  recording: boolean;
  paused: boolean;
  /** マイクを開き直していて、まだ再開できない。 */
  waitingDevice: boolean;
  hasContent: boolean;
  hasAudio: boolean;
  readOnly: boolean;
  saving: boolean;
  asrRunning: boolean;
  recognitionDisabledReason: string | undefined;
  inputDevices: InputDevicesView | null;
  asr: StatusView["asr"] | undefined;
  playback: PlaybackView | null;
  sampleRate: number;
  bindings: Bindings;
  run: (command: Command) => Promise<CommandResult>;
  onStartRecording: () => void;
  /** 録音を終えるかを確かめる。 */
  onStopRecording: () => void;
  /** 録音のミニウィンドウを開く（使えなければ出さない）。 */
  onOpenMiniWindow: (() => void) | undefined;
  onTogglePlay: () => void;
  onSeekBy: (seconds: number) => void;
  onSetPoint: (point: "a" | "b") => void;
}) {
  return (
    <>
      <IconButton
        icon={recording ? Square : Mic}
        text={recording ? "録音停止" : "録音"}
        label={withKey(recording ? "録音を止める" : "録音を始める", bindings.toggleRecording[0])}
        tip={
          recording
            ? "録音を終えます。次の録音は新しい文書になるので、続けて録るときは「一時停止」を使います。"
            : `${
                {
                  meeting: "マイクと PC の音（Web会議の相手の声）の両方",
                  mic: "マイクの音",
                  loopback: "PC で鳴っている音",
                }[activeSource(inputDevices).kind]
              }を録りながら、話した内容を文字にします。${
                hasContent ? "今の文書とは別の、新しい文書に録ります。" : ""
              }`
        }
        tone="recording"
        pressed={recording}
        disabled={readOnly || (!recording && (asrRunning || saving))}
        onClick={() => {
          if (recording) onStopRecording();
          else onStartRecording();
        }}
      />
      {recording && (
        <IconButton
          icon={paused ? Play : Pause}
          text={paused ? "録音再開" : "録音休止"}
          label={withKey(paused ? "録音を再開する" : "録音を一時停止する", bindings.pauseRecording[0])}
          tip={
            paused
              ? "同じ文書に、続きから録音します。"
              : "録音を休みます。再開すると、同じ文書に続けて録れます。"
          }
          tone="recording"
          pressed={paused}
          disabled={paused && waitingDevice}
          onClick={() =>
            void run({
              type: paused ? "ResumeRecording" : "PauseRecording",
            })
          }
        />
      )}
      {onOpenMiniWindow && (
        <IconButton
          icon={PictureInPicture2}
          text="ミニ画面"
          data-more={3}
          label={withKey("録音のミニウィンドウを開く", bindings.openMiniWindow[0])}
          tip="ほかのアプリの手前に、録音時間と文字を見せる小さな窓を出します。録音中は自動で出ます。"
          onClick={onOpenMiniWindow}
        />
      )}
      <RecognitionButton
        asr={asr}
        disabledReason={recognitionDisabledReason}
        startKeys={keysLabel(bindings, "startRecognition")}
        stopKey={bindings.stopRecognition[0]}
        onCommand={run}
      />
      <PlaybackControls
        playback={playback}
        onCommand={run}
        onTogglePlay={onTogglePlay}
        onSeekBy={onSeekBy}
        onSetPoint={onSetPoint}
        sampleRate={sampleRate}
        disabled={!hasAudio}
        keys={{
          play: bindings.togglePlayback[0],
          loop: bindings.cyclePlaybackMode[0],
          back: bindings.seekBack[0],
          forward: bindings.seekForward[0],
          a: bindings.setLoopA[0],
          b: bindings.setLoopB[0],
          stop: bindings.stopPlayback[0],
          clear: bindings.clearLoopPoints[0],
          off: bindings.loopOff[0],
          segment: bindings.loopSegment[0],
          range: bindings.loopRange[0],
        }}
      />
    </>
  );
}
