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
          text={recording ? "録音停止" : "録音"} main
        label={withKey(
          recording
            ? "録音を止める（止めた後は新しい文書で録音します。続けて録るには一時停止）"
            : `${hasContent ? "新しい文書で" : ""}録音を始める（${
                activeSource(inputDevices).kind === "loopback"
                  ? "PC の音"
                  : "マイク"
              }）`,
          bindings.toggleRecording[0],
        )}
        tone="recording"
        pressed={recording}
        disabled={readOnly || (!recording && (asrRunning || saving))}
        onClick={() => {
          if (recording) void run({ type: "StopRecording" });
          else onStartRecording();
        }}
      />
      {recording && (
        <IconButton
          icon={paused ? Play : Pause}
          text={paused ? "録音再開" : "一時停止"} main
          label={withKey(paused ? "録音を再開する" : "録音を一時停止する", bindings.pauseRecording[0])}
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
          label={withKey("録音のミニウィンドウを開く（常に手前に表示）", bindings.openMiniWindow[0])}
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
