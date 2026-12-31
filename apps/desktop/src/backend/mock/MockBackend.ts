// Mock Backend（UI担当）。Tauri なしでブラウザ・Storybook から画面を確認するための実装。
import { emptyMetadata, localTimestamp } from "../../app/projectMetadata.ts";
import { MockChangeLog } from "./changeLog.ts";
import {
  CONTRACT_VERSION,
  type AsrRecoveryCandidateView,
  type Command,
  type CommandResult,
  type CoreEvent,
  type DocumentView,
  type PlaybackView,
  type SegmentView,
  type StatusView,
  type StreamEvent,
} from "@desktop-asr/contract";
import type { Backend, Unsubscribe } from "../Backend.ts";
import { extractedSegments } from "../../app/bodyEditing.ts";
import { MOCK_FILE_ROOTS, mockListDirectory, mockWriteFile } from "./mockFs.ts";
import {
  advanceRunningBatch,
  batchSnapshotEvents,
  handleBatchCommand,
  initialBatchBundle,
} from "./batchOps.ts";
import { commitRecut, handleEditCommand, opSegmentIds, withSpeaker, type EditMutators } from "./editOps.ts";
import {
  handleProjectCommand,
  initialProjectBundle,
  markProjectDirty,
  projectSnapshotEvents,
} from "./projectOps.ts";
import { trimDocument } from "./trimOps.ts";
import {
  handleRecognitionCommand,
  initialRecognitionBundle,
  recognitionSnapshotEvents,
} from "./recognitionOps.ts";
import {
  handleRecoveryCommand,
  initialRecoveryBundle,
  recoverySnapshotEvents,
} from "./recoveryOps.ts";
import {
  RATE,
  type ScenarioName,
  id,
  idleStatus,
  loadScenario,
} from "./scenarios.ts";
import {
  handleSettingsCommand,
  initialSettingsBundle,
  settingsSnapshotEvents,
} from "./settingsOps.ts";
import { applyMarkedOps, graphemes, startsField } from "./textOps.ts";
import { chunkEdgeRange } from "../../app/timelineView.ts";
import { amplitudeDbfs } from "../../app/inputLevel.ts";
import {
  handleInputDeviceCommand,
  type InputDeviceState,
} from "./inputDevices.ts";

/** 音声ファイル全体の文字起こしの Job（Mock では同時に 1 つ）。 */
const WHOLE_FILE_JOB = "mock-whole-file";

interface HistoryEntry {
  document: DocumentView;
  label: string;
}

function cloneDocument(document: DocumentView): DocumentView {
  return structuredClone(document);
}

function replaceSegment(
  document: DocumentView,
  segmentId: string,
  next: SegmentView,
): DocumentView {
  const index = document.segments.findIndex((s) => s.id === segmentId);
  if (index < 0) return document;
  const segments = [...document.segments];
  segments[index] = next;
  return { ...document, segments };
}

function speakerSpansForText(
  text: string,
  speakerId: string | null,
): SegmentView["speakerSpans"] {
  return [{ from: 0, to: graphemes(text).length, speakerId }];
}

function defaultPlayback(): PlaybackView {
  return {
    mode: "stop",
    loopMode: "segment",
    loopA: null,
    loopB: null,
    cue: null,
    segmentId: null,
    rate: 1,
    volume: 1,
  };
}

/** Mock で「既にある」とみなすパス（上書きの事前確認を試すため）。 */
export const MOCK_EXISTING_PATHS = [
  "C:/Users/mock/Documents/サンプル会議.vdoc",
];

let mockMaximized = false;
const mockFrameHandlers = new Set<(maximized: boolean) => void>();

export function createMockBackend(name: ScenarioName = "idle"): Backend {
  const scenario = loadScenario(name);
  let document = cloneDocument(scenario.document);
  let status: StatusView = structuredClone(scenario.status);
  let asrRecovery: AsrRecoveryCandidateView[] =
    name === "recoveries"
      ? [{ journalId: "journal-1", jobId: "job-1", generation: 3, lifecycle: "interrupted" }]
      : [];
  let playback = defaultPlayback();
  const projectBundle = initialProjectBundle(name);
  const settingsBundle = initialSettingsBundle();
  const batchBundle = initialBatchBundle(name === "batch");
  const recognitionBundle = initialRecognitionBundle(
    document,
    name === "rerecognition",
  );
  const recoveryBundle = initialRecoveryBundle(name === "recoveries");
  if (recognitionBundle.locks.length > 0) {
    document = {
      ...document,
      locks: structuredClone(recognitionBundle.locks),
      segments: document.segments.map((s) => ({
        ...s,
        locked: recognitionBundle.locks.some((l) =>
          l.lockedSegmentIds.includes(s.id),
        ),
      })),
    };
  }
  const undoStack: HistoryEntry[] = [];
  const changeLog = new MockChangeLog();
  const redoStack: HistoryEntry[] = [];
  const handlers = new Set<(event: CoreEvent) => void>();
  const streamHandlers = new Set<(event: StreamEvent) => void>();

  let recordingJobId = id("j", 1);
  let partialGeneration = 0;
  let capturedUntil = status.recording.capturedUntil ?? 0;
  let persistedUntil = status.recording.persistedUntil ?? 0;
  let playbackPosition = 0;
  let streamTimers: ReturnType<typeof setInterval>[] = [];
  let nextSegmentSerial = document.segments.length + 1;

  const emit = (events: CoreEvent[], to: Iterable<(e: CoreEvent) => void>) =>
    queueMicrotask(() => {
      for (const handler of to) for (const event of events) handler(event);
    });

  const emitAll = (events: CoreEvent[]) => emit(events, handlers);

  if (name === "batch") {
    batchBundle.timers.push(
      setInterval(() => {
        advanceRunningBatch(batchBundle, {
          getStatus: () => status,
          setStatus: (next) => {
            status = next;
          },
          emitAll,
        });
      }, 2000),
    );
  }

  const emitStream = (event: StreamEvent) => {
    queueMicrotask(() => {
      for (const handler of streamHandlers) handler(event);
    });
  };

  const clearStreamTimers = () => {
    for (const timer of streamTimers) clearInterval(timer);
    streamTimers = [];
  };

  const undoEvent = (): CoreEvent => ({
    type: "UndoStateChanged",
    canUndo: undoStack.length > 0,
    canRedo: redoStack.length > 0,
    undoLabel: undoStack.at(-1)?.label ?? null,
    redoLabel: redoStack.at(-1)?.label ?? null,
  });

  const snapshot = (): CoreEvent[] => [
    { type: "DocumentSnapshot", document: cloneDocument(document) },
    undoEvent(),
    { type: "StatusChanged", status: structuredClone(status) },
    { type: "PlaybackStateChanged", playback: structuredClone(playback) },
    ...projectSnapshotEvents(projectBundle),
    ...settingsSnapshotEvents(settingsBundle),
    ...batchSnapshotEvents(batchBundle),
    ...recognitionSnapshotEvents(recognitionBundle),
    ...recoverySnapshotEvents(recoveryBundle),
  ];

  const inputDeviceState: InputDeviceState = {
    selected: null,
    channels: null,
    levelTest: null,
  };

  const pushHistory = (label: string) => {
    undoStack.push({ document: cloneDocument(document), label });
    redoStack.length = 0;
  };

  const markDirty = () => {
    status = {
      ...status,
      save: { state: "dirty", lastSavedAt: status.save.lastSavedAt },
    };
    markProjectDirty(projectBundle);
  };

  /** 録音の開始・終了時刻を、まだ入っていなければ文書情報に入れる（コアと同じ）。 */
  const fillRecordedTime = (key: "recordedAt" | "recordedEndAt") => {
    const metadata = projectBundle.project.metadata ?? emptyMetadata();
    if (metadata[key]) return;
    projectBundle.project = {
      ...projectBundle.project,
      metadata: { ...metadata, [key]: localTimestamp(new Date()) },
    };
    markDirty();
    emitAll([{ type: "ProjectChanged", project: structuredClone(projectBundle.project) }]);
  };

  const patchSegment = (
    segmentId: string,
    mutate: (segment: SegmentView) => SegmentView | null,
    label: string,
  ): CommandResult => {
    const index = document.segments.findIndex((s) => s.id === segmentId);
    const current = index >= 0 ? document.segments[index] : undefined;
    if (!current) {
      return {
        status: "rejected",
        code: "NoTargetSegment",
        message: "対象のセグメントがありません。",
      };
    }
    if (current.locked) {
      return {
        status: "rejected",
        code: "Locked",
        message: "再認識中のため操作できません。",
      };
    }
    const next = mutate(current);
    if (!next) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "対象が見つからないか、適用できませんでした。",
      };
    }
    const baseRevision = document.docRevision;
    const afterId = index > 0 ? document.segments[index - 1]!.id : null;
    pushHistory(label);
    document = {
      ...replaceSegment(document, segmentId, next),
      docRevision: baseRevision + 1,
    };
    markDirty();
    emitAll([
      {
        type: "DocumentPatch",
        patch: {
          baseRevision,
          docRevision: document.docRevision,
          segmentBlocks: [
            {
              afterId,
              removeIds: [segmentId],
              insert: [next],
            },
          ],
        },
      },
      undoEvent(),
      { type: "StatusChanged", status: structuredClone(status) },
      {
        type: "ProjectChanged",
        project: structuredClone(projectBundle.project),
      },
    ]);
    return { status: "accepted" };
  };

  const startRecordingStreams = () => {
    clearStreamTimers();
    streamTimers.push(
      setInterval(() => {
        capturedUntil += RATE / 10;
        persistedUntil = Math.max(0, capturedUntil - RATE);
        status = {
          ...status,
          recording: {
            ...status.recording,
            state: "recording",
            capturedUntil,
            persistedUntil,
            persistence: "ok",
          },
        };
        const level = 0.15 + Math.random() * 0.7;
        emitStream({ type: "InputLevel", channels: [amplitudeDbfs(level)] });
        emitStream({
          type: "RecordingHead",
          capturedUntil,
          persistedUntil,
        });
      }, 100),
    );
    streamTimers.push(
      setInterval(() => {
        if (!settingsBundle.asr.livePartials) return;
        partialGeneration += 1;
        const anchor = document.segments.at(-1)?.id ?? null;
        const dots = ".".repeat((partialGeneration % 3) + 1);
        emitAll([
          {
            type: "PartialUpdated",
            partial: {
              jobId: recordingJobId,
              generation: partialGeneration,
              anchorAfterSegmentId: anchor,
              text: `認識中の文言${dots}`,
              others: [],
            },
          },
        ]);
      }, 180),
    );
  };

  const stopPlaybackStreams = () => {
    streamTimers = streamTimers.filter((timer) => {
      // 録音タイマーと共用のため、再生開始時は clear して作り直す
      clearInterval(timer);
      return false;
    });
  };

  /** 鳴らす範囲（コアの loop_span と同じ決め方）。使えなければ null。 */
  const loopSpan = (
    mode: PlaybackView["loopMode"],
  ): { start: number; end: number; looping: boolean } | null => {
    const total = document.audio?.totalSamples ?? RATE * 60;
    if (mode === "off" || (mode === "segment" && document.segments.length === 0)) return { start: 0, end: total, looping: false };
    if (mode === "segment") {
      const seg = document.segments.find((s) => s.id === playback.segmentId);
      return seg && seg.end > seg.start ? { start: seg.start, end: seg.end, looping: true } : null;
    }
    const { loopA, loopB } = playback;
    return loopA !== null && loopB !== null && loopA < loopB
      ? { start: loopA, end: loopB, looping: true }
      : null;
  };
  const emitPlayback = () =>
    emitAll([{ type: "PlaybackStateChanged", playback: structuredClone(playback) }]);

  const startPlaybackStreams = () => {
    clearStreamTimers();
    streamTimers.push(
      setInterval(() => {
        const span = loopSpan(playback.loopMode) ?? loopSpan("off")!;
        const step = Math.floor((RATE / 10) * playback.rate);
        playbackPosition += step;
        if (playbackPosition >= span.end || playbackPosition < span.start) {
          if (!span.looping && playbackPosition >= span.end) {
            // ループなしは終わりで止まる。
            stopPlaybackStreams();
            playback = { ...playback, mode: "stop", cue: null };
            emitPlayback();
            return;
          }
          const len = span.end - span.start;
          const into = playbackPosition - span.start;
          playbackPosition = span.start + (((into % len) + len) % len);
        }
        emitStream({
          type: "PlaybackPosition",
          position: playbackPosition,
        });
      }, 100),
    );
  };

  // 録音シナリオで開いたときは Stream を開始する
  if (status.recording.state === "recording") {
    startRecordingStreams();
  }

  const rejectIfReadOnly = (): CommandResult | null => {
    if (!projectBundle.project.readOnly) return null;
    return {
      status: "rejected",
      code: "Locked",
      message:
        projectBundle.project.readOnly + " 名前を付けて保存すると編集できます。",
    };
  };

  const alarm = { timer: 0, handlers: new Set<() => void>() };
  return {
    kind: "mock",
    contractVersion: async () => CONTRACT_VERSION,
    // 「このアプリについて」の見本（プレビュー用）。
    appInfo: async () => ({
      version: "0.2.0",
      asrVersion: "0.20.0",
      asrProblem: null,
      notices: [
        { id: "app/desktop-asr.LICENSE.txt", group: "app", name: "desktop-asr.LICENSE.txt" },
        { id: "app/third-party-notices.txt", group: "app", name: "third-party-notices.txt" },
        { id: "asr/onnxruntime.LICENSE.txt", group: "asr", name: "onnxruntime.LICENSE.txt" },
        { id: "asr/sherpa-onnx.LICENSE.txt", group: "asr", name: "sherpa-onnx.LICENSE.txt" },
      ],
    }),
    readNotice: async (id: string) =>
      `${id}\n\n（プレビューの見本です。アプリでは同梱のライセンス文書の本文を表示します。）`,
    // 試しの既存ファイル（上書きの事前確認を見るため）。
    pathExists: async (path: string) => MOCK_EXISTING_PATHS.includes(path),
    fileRoots: async () => MOCK_FILE_ROOTS,
    listDirectory: async (path: string) => mockListDirectory(path),
    writeFile: async (path: string, data: Uint8Array) => mockWriteFile(path, data),
    directoryWritable: async (path: string) =>
      !path.toLowerCase().includes("nowrite"),
    tempDir: async () => "C:/Users/mock/AppData/Local/Temp/desktop-asr",
    // ブラウザでは別のタブ（小窓）で録音のミニウィンドウを開く（同じ録音シナリオの Mock）。
    windowFrame: {
      system: "linux",
      drag: () => {},
      minimize: () => {},
      toggleMaximize() {
        mockMaximized = !mockMaximized;
        for (const handler of mockFrameHandlers) handler(mockMaximized);
      },
      close: () => {},
      onMaximized(handler) {
        mockFrameHandlers.add(handler);
        handler(mockMaximized);
        return () => mockFrameHandlers.delete(handler);
      },
    },
    openRecorderWindow: async () => {
      window.open(
        `${window.location.pathname}?view=recorder#recording`,
        "desktop-asr-recorder",
        "popup,width=380,height=170",
      );
    },
    aacExport: true,
    showMainWindow: async () => {
      window.opener?.focus();
    },
    closeRecorderWindow: async () => {
      window.close();
    },
    // タスクバーの代わりにタブの題で見せる。
    setAlarm: async (at) => {
      window.clearTimeout(alarm.timer);
      if (at === null) return;
      alarm.timer = window.setTimeout(() => {
        for (const handler of alarm.handlers) handler();
      }, Math.min(2 ** 31 - 1, Math.max(0, at - Date.now() + 5)));
    },
    onAlarm(handler) {
      alarm.handlers.add(handler);
      return () => alarm.handlers.delete(handler);
    },
    documentsDir: async () => "C:/Users/mock/Documents",
    setTaskbarStatus: async ({ label }) => {
      window.document.title = label ? `${label} — VDoc Studio` : "VDoc Studio";
    },
    notify: async () => {},
    async invoke(command: Command): Promise<CommandResult> {
      const before = document;
      const undoDepth = undoStack.length;
      const redoDepth = redoStack.length;
      const lastUndo = undoStack.at(-1)?.label;
      const lastRedo = redoStack.at(-1)?.label;
      const result = await (async (): Promise<CommandResult> => {
      if (command.type === "GetDocumentSnapshot") {
        emitAll(snapshot());
        return { status: "accepted" };
      }
      if (command.type === "GetChangeHistory") {
        emitAll([changeLog.event(command.segmentId)]);
        return { status: "accepted" };
      }

      if (command.type === "StartRecording") {
        const locked = rejectIfReadOnly();
        if (locked) return locked;
        // 録音を始めると入力レベルの確認は止まる（コアと同じ）。
        if (inputDeviceState.levelTest !== null) {
          handleInputDeviceCommand(
            { type: "SetInputLevelTest", active: false },
            inputDeviceState,
            emitAll,
          );
        }
        if (
          status.recording.state === "recording" ||
          status.recording.state === "paused" ||
          status.recording.state === "starting"
        ) {
          return {
            status: "rejected",
            code: "InvariantViolation",
            message: "すでに録音中です。",
          };
        }
        recordingJobId = id("j", Date.now() % 1_000_000);
        partialGeneration = 0;
        capturedUntil = 0;
        persistedUntil = 0;
        playback = { ...playback, mode: "stop" };
        status = {
          ...status,
          recording: {
            state: "recording",
            device: "Mock Mic",
            channels: 1,
            capturedUntil,
            persistedUntil,
            persistence: "ok",
          },
          engines: { live: "preparing", offline: "released" },
          asr: {
            state: "running",
            stage: "認識中",
            progress: { kind: "indeterminate" },
            resumable: false,
          },
          save: { state: "dirty", lastSavedAt: status.save.lastSavedAt },
        };
        emitAll([
          { type: "StatusChanged", status: structuredClone(status) },
          {
            type: "PlaybackStateChanged",
            playback: structuredClone(playback),
          },
        ]);
        startRecordingStreams();
        fillRecordedTime("recordedAt");
        return { status: "accepted" };
      }

      if (
        command.type === "PauseRecording" ||
        command.type === "ResumeRecording"
      ) {
        const state = status.recording.state;
        if (state !== "recording" && state !== "paused") {
          return {
            status: "rejected",
            code: "NoTargetSegment",
            message: "録音していません。",
          };
        }
        const pause = command.type === "PauseRecording";
        if ((state === "paused") === pause) return { status: "accepted" };
        // 一時停止中は録音時間も文字も進めない（コアと同じ）。
        if (pause) clearStreamTimers();
        else startRecordingStreams();
        status = {
          ...status,
          recording: { ...status.recording, state: pause ? "paused" : "recording" },
        };
        emitAll([{ type: "StatusChanged", status: structuredClone(status) }]);
        return { status: "accepted" };
      }

      if (command.type === "StopRecording") {
        if (
          status.recording.state !== "recording" &&
          status.recording.state !== "paused" &&
          status.recording.state !== "starting"
        ) {
          return {
            status: "rejected",
            code: "InvariantViolation",
            message: "録音していません。",
          };
        }
        clearStreamTimers();
        fillRecordedTime("recordedEndAt");
        const jobId = recordingJobId;
        emitAll([{ type: "PartialCleared", jobId }]);
        status = {
          ...idleStatus(),
          save: { state: "dirty", lastSavedAt: status.save.lastSavedAt },
        };
        emitAll([{ type: "StatusChanged", status: structuredClone(status) }]);
        return { status: "accepted" };
      }

      if (command.type === "SetPlaybackMode") {
        const was = playback.mode;
        if (command.mode === "playing") {
          if (was === "playing") return { status: "accepted" };
          const span = loopSpan(playback.loopMode);
          if (!span) {
            return {
              status: "rejected",
              code: playback.loopMode === "segment" ? "NoTargetSegment" : "InvariantViolation",
              message:
                playback.loopMode === "segment"
                  ? "くり返すセグメントがありません。本文にカーソルを置いてください。"
                  : "A-B ループの A と B を両方決めてください。",
            };
          }
          const caret = document.segments.find((s) => s.id === playback.segmentId)?.start;
          const at = playback.cue ?? caret ?? span.start;
          playbackPosition =
            span.looping && (at < span.start || at >= span.end)
              ? span.start
              : Math.min(Math.max(at, span.start), span.end - 1);
          playback = { ...playback, mode: "playing", cue: null };
          startPlaybackStreams();
        } else if (command.mode === "paused") {
          if (was !== "playing") return { status: "accepted" };
          stopPlaybackStreams();
          playback = { ...playback, mode: "paused", cue: playbackPosition };
        } else {
          stopPlaybackStreams();
          playback = { ...playback, mode: "stop", cue: null };
        }
        emitPlayback();
        emitStream({ type: "PlaybackPosition", position: playbackPosition });
        return { status: "accepted" };
      }

      if (command.type === "SetLoop") {
        const span = loopSpan(command.mode);
        if (!span && (command.mode === "range" || playback.mode === "playing")) {
          return {
            status: "rejected",
            code: command.mode === "segment" ? "NoTargetSegment" : "InvariantViolation",
            message:
              command.mode === "segment"
                ? "くり返すセグメントがありません。本文にカーソルを置いてください。"
                : "A-B ループの A と B を両方決めてください。",
          };
        }
        playback = { ...playback, loopMode: command.mode };
        if (span && playback.mode === "playing" &&
          (playbackPosition < span.start || playbackPosition >= span.end)) {
          playbackPosition = span.start;
        }
        emitPlayback();
        return { status: "accepted" };
      }

      if (command.type === "SetLoopPoints") {
        const { a, b } = command;
        if (a !== null && b !== null && a >= b) {
          return {
            status: "rejected",
            code: "InvariantViolation",
            message: "A は B より前に置いてください。",
          };
        }
        playback = { ...playback, loopA: a, loopB: b };
        if (playback.loopMode === "range" && !loopSpan("range")) {
          playback = { ...playback, loopMode: loopSpan("segment") || playback.mode !== "playing" ? "segment" : "off" };
        }
        emitPlayback();
        return { status: "accepted" };
      }

      if (command.type === "SetLoopSegment") {
        if (playback.segmentId === command.segmentId) return { status: "accepted" };
        playback = { ...playback, segmentId: command.segmentId };
        const segment = document.segments.find((s) => s.id === command.segmentId);
        if (playback.mode !== "playing") {
          const cue = playback.cue;
          if (cue !== null && !(segment && cue >= segment.start && cue < segment.end)) {
            playback = { ...playback, cue: null };
          }
        } else if (playback.loopMode === "segment" && segment) {
          if (playbackPosition < segment.start || playbackPosition >= segment.end) playbackPosition = segment.start;
          emitStream({ type: "PlaybackPosition", position: playbackPosition });
        }
        emitPlayback();
        return { status: "accepted" };
      }

      if (command.type === "PlayFromText") {
        const segment = document.segments.find((s) => s.id === command.at.segmentId);
        const before = playback;
        playback = { ...playback, segmentId: command.at.segmentId };
        const span = segment && loopSpan(command.loopMode);
        if (!segment || !span) {
          playback = before;
          return { status: "rejected", code: "NoTargetSegment", message: "セグメントが見つかりません。" };
        }
        // 文字ごとの時刻は持たないので、文字の位置で割り振る。
        const { length } = graphemes(segment.text);
        const offset = command.at.offset < length ? command.at.offset : 0;
        const at = segment.start + ((segment.end - segment.start) * offset) / length;
        playbackPosition = Math.min(Math.max(Math.round(at), span.start), span.end - 1);
        const was = playback.mode;
        playback = { ...playback, mode: "playing", cue: null, loopMode: command.loopMode };
        if (was !== "playing") startPlaybackStreams();
        emitPlayback();
        return { status: "accepted" };
      }

      if (command.type === "Seek") {
        const span =
          playback.mode === "playing"
            ? (loopSpan(playback.loopMode) ?? loopSpan("off")!)
            : loopSpan("off")!;
        playbackPosition = Math.min(Math.max(command.position, span.start), span.end - 1);
        if (playback.mode !== "playing") {
          playback = { ...playback, cue: playbackPosition };
          emitPlayback();
        }
        emitStream({ type: "PlaybackPosition", position: playbackPosition });
        return { status: "accepted" };
      }

      if (command.type === "SetRate") {
        const rate = Math.min(5, Math.max(0.5, command.rate));
        playback = { ...playback, rate };
        emitAll([
          {
            type: "PlaybackStateChanged",
            playback: structuredClone(playback),
          },
        ]);
        return { status: "accepted" };
      }

      if (command.type === "SetVolume") {
        const volume = Math.min(1, Math.max(0, command.volume));
        playback = { ...playback, volume };
        emitAll([
          {
            type: "PlaybackStateChanged",
            playback: structuredClone(playback),
          },
        ]);
        return { status: "accepted" };
      }

      // 中断された認識の復旧（再起動後の復旧）。復旧の場面に 1 件だけ候補を置く。
      if (command.type === "RefreshAsrRecoveryCandidates") {
        emitAll([{ type: "AsrRecoveryCandidatesChanged", candidates: structuredClone(asrRecovery) }]);
        return { status: "accepted" };
      }
      if (command.type === "RecoverAsrJournal") {
        if (!asrRecovery.some((c) => c.journalId === command.journalId)) {
          return {
            status: "rejected",
            code: "UnknownItem",
            message: "復旧できる認識が見つかりません。",
          };
        }
        asrRecovery = asrRecovery.filter((c) => c.journalId !== command.journalId);
        emitAll([
          { type: "AsrRecoveryCandidatesChanged", candidates: structuredClone(asrRecovery) },
          {
            type: "Notice",
            level: "info",
            code: "asr_recovered",
            message: "中断していた認識を復旧しました",
          },
        ]);
        return { status: "accepted" };
      }

      const projectResult = handleProjectCommand(command, projectBundle, {
        getDocument: () => document,
        setDocument: (next) => {
          document = next;
          nextSegmentSerial = document.segments.length + 1;
        },
        getStatus: () => status,
        setStatus: (next) => {
          status = next;
        },
        clearHistory: () => {
          undoStack.length = 0;
          redoStack.length = 0;
        },
        emitAll,
        fullSnapshot: snapshot,
      });
      if (projectResult) return projectResult;

      const settingsResult = handleSettingsCommand(command, settingsBundle, {
        emitAll,
      });
      if (settingsResult) return settingsResult;

      const batchResult = handleBatchCommand(command, batchBundle, {
        getStatus: () => status,
        setStatus: (next) => {
          status = next;
        },
        emitAll,
      });
      if (batchResult) return batchResult;

      if (
        command.type === "RequestReRecognition" ||
        command.type === "ReRecognizeRange" ||
        command.type === "ReRecognizeSelection" ||
        command.type === "MoveChunkBoundary" ||
        command.type === "JoinIntoChunk" ||
        command.type === "ExtractChunk" ||
        command.type === "CreateChunk" ||
        command.type === "RecutChunk" ||
        command.type === "ClearRange" ||
        command.type === "StartRecognition" ||
        command.type === "CommitSegmentEdit" ||
        command.type === "SplitSegment" ||
        command.type === "SplitAt" ||
        command.type === "BreakParagraph" ||
        command.type === "JoinParagraph" ||
        command.type === "MergeSegments" ||
        command.type === "MoveSegmentBoundary" ||
        command.type === "SetSegmentsReviewed" ||
        command.type === "SetSegmentNote" ||
        command.type === "ReplaceInSegments" ||
        command.type === "MergeChunks" ||
        command.type === "AssignSpeaker" ||
        command.type === "CreateSpeaker" ||
        command.type === "RenameSpeaker" ||
        command.type === "MergeSpeakers" ||
        command.type === "DeleteSpeaker" ||
        command.type === "SetSpeakerRole" ||
        command.type === "ApplySuggestion" ||
        command.type === "DismissSuggestion" ||
        command.type === "TrimAudio" ||
        command.type === "Undo" ||
        command.type === "Redo"
      ) {
        const locked = rejectIfReadOnly();
        if (locked) return locked;
      }

      if (command.type === "CancelJob" && command.jobId === status.asr.jobId) {
        const setAsr = (asr: StatusView["asr"]) => {
          status = { ...status, asr };
        };
        setAsr({ ...status.asr, state: "cancelling", stage: "中止しています" });
        emitAll([{ type: "StatusChanged", status: structuredClone(status) }]);
        setTimeout(() => {
          setAsr({
            state: "idle",
            progress: { kind: "none" },
            resumable: document.segments.length > 0,
          });
          emitAll([
            { type: "StatusChanged", status: structuredClone(status) },
            {
              type: "Notice",
              level: "info",
              code: "recognitionStopped",
              message: "文字起こしを停止しました（Mock）。",
            },
          ]);
        }, 400);
        return { status: "accepted" };
      }

      const editMutators: EditMutators = {
        getDocument: () => document,
        setDocument: (next) => {
          document = next;
        },
        getStatus: () => status,
        setStatus: (next) => {
          status = next;
        },
        pushHistory,
        undoEvent,
        emitAll,
        nextSegmentSerial: () => nextSegmentSerial,
        bumpSegmentSerial: () => {
          nextSegmentSerial += 1;
        },
        markDirty,
      };
      const recognitionResult = handleRecognitionCommand(
        command,
        recognitionBundle,
        {
          getDocument: () => document,
          setDocument: (next) => {
            document = next;
          },
          getStatus: () => status,
          setStatus: (next) => {
            status = next;
          },
          emitAll,
          // 1 秒に満たない区間では、文字が出なかったことにする。
          insertHeard: (heard) => {
            if (heard.to - heard.from < RATE) {
              emitAll([
                {
                  type: "Notice",
                  level: "info",
                  code: "chunkNotHeard",
                  message: "選んだ区間から文字は出ませんでした（Mock）。",
                },
              ]);
              return;
            }
            const text = "ここは新しく認識した文です。";
            if (heard.type === "RecutChunk") commitRecut(editMutators, { start: heard.from, end: heard.to }, text);
            else void this.invoke({ ...heard, baseDocRevision: document.docRevision, text });
          },
        },
      );
      if (recognitionResult) return recognitionResult;

      const deviceResult = handleInputDeviceCommand(
        command,
        inputDeviceState,
        emitAll,
        emitStream,
      );
      if (deviceResult) return deviceResult;

      if (command.type === "JoinParagraph" && command.baseDocRevision === document.docRevision) {
        // つなぎ目の両側が別のチャンクなら、発話もチャンクも 1 つにする。
        const index = document.segments.findIndex((s) => s.id === command.segmentIds[0]);
        const [before, after] = [document.segments[index - 1], document.segments[index]];
        if (
          before &&
          after &&
          before.end <= after.start &&
          new Set([...before.chunkIds, ...after.chunkIds]).size > 1
        ) {
          const joined = await this.invoke({
            type: "MergeSegments",
            baseDocRevision: command.baseDocRevision,
            segmentIds: [before.id, after.id],
            joinChunks: true,
          });
          if (joined.status === "rejected") return joined;
          const rest = new Set(command.segmentIds);
          document = {
            ...document,
            segments: document.segments.map((s, i) =>
              i === index - 1 || rest.has(s.id) ? withSpeaker(s, command.speakerId) : s,
            ),
            docRevision: document.docRevision + 1,
          };
          emitAll([{ type: "DocumentSnapshot", document: cloneDocument(document) }]);
          return { status: "accepted" };
        }
      }

      if (
        command.type === "JoinIntoChunk" ||
        (command.type === "MergeSegments" && command.joinChunks)
      ) {
        const chosen = document.segments.filter((s) => command.segmentIds.includes(s.id));
        const chunkIds = new Set(chosen.flatMap((s) => s.chunkIds));
        if (chunkIds.size < 2) {
          if (command.type === "MergeSegments") return this.invoke({ ...command, joinChunks: false });
          return {
            status: "rejected",
            code: "InvariantViolation",
            message: "結合には2つ以上のチャンクが必要です。",
          };
        }
        const merged = await this.invoke({
          type: "MergeSegments",
          baseDocRevision: command.baseDocRevision,
          segmentIds: command.segmentIds,
        });
        if (merged.status === "rejected") return merged;
        const [first, ...rest] = document.chunks.filter((c) => chunkIds.has(c.id));
        const joined = { ...first!, end: rest.at(-1)!.end };
        const gone = new Set(rest.map((c) => c.id));
        document = {
          ...document,
          chunks: document.chunks.flatMap((c) =>
            c.id === joined.id ? [joined] : gone.has(c.id) ? [] : [c],
          ),
          segments: document.segments.map((s) =>
            s.chunkIds.some((id) => gone.has(id))
              ? { ...s, chunkIds: [...new Set(s.chunkIds.map((id) => (gone.has(id) ? joined.id : id)))] }
              : s,
          ),
          docRevision: document.docRevision + 1,
        };
        emitAll([{ type: "DocumentSnapshot", document: cloneDocument(document) }]);
        return { status: "accepted" };
      }

      const editResult = handleEditCommand(command, editMutators);
      if (editResult) return editResult;

      if (command.type === "TrimAudio") {
        const next = trimDocument(document, command);
        if ("status" in next) return next;
        if (!next.trim && !document.trim) return { status: "accepted" };
        pushHistory(next.trim ? "前後の切り取り" : "切り取りをやめる");
        document = { ...next, docRevision: document.docRevision + 1 };
        markDirty();
        emitAll(snapshot());
        return { status: "accepted" };
      }

      if (command.type === "StartRecognition") {
        if (status.engines.live === "error") {
          return {
            status: "rejected",
            code: "FeatureUnavailable",
            message: "認識エンジンが使えません。",
          };
        }
        status = {
          ...status,
          asr: {
            state: "running",
            stage: "認識中",
            progress: { kind: "indeterminate" },
            jobId: WHOLE_FILE_JOB,
            resumable: false,
          },
          engines: { ...status.engines, live: "preparing" },
        };
        emitAll([
          { type: "StatusChanged", status: structuredClone(status) },
          {
            type: "Notice",
            level: "info",
            code: "recognitionStarted",
            message: "文字起こしを開始しました（Mock）。",
          },
        ]);
        return { status: "accepted" };
      }

      if (command.type === "SplitAt") {
        // Mock は文字の時刻を持たないので、等間隔とみなす。
        const segment = document.segments.findLast((s) => s.start < command.at && command.at < s.end);
        const length = segment ? graphemes(segment.text).length : 0;
        if (!segment || length < 2) {
          return { status: "rejected", code: "SplitAtEdge", message: "ここには分けられる文字がありません。" };
        }
        const share = (command.at - segment.start) / (segment.end - segment.start);
        const offset = Math.min(length - 1, Math.max(1, Math.round(share * length)));
        return this.invoke({ ...command, type: "SplitSegment", at: { segmentId: segment.id, offset } });
      }
      if (command.type === "LocateText") {
        const { at } = command;
        const index = document.segments.findIndex((s) => s.id === at.segmentId);
        const segment = document.segments[index];
        if (!segment) {
          return { status: "rejected", code: "NoTargetSegment", message: "セグメントが見つかりません。" };
        }
        // Mock は文字の時刻を持たないので、等間隔とみなす。
        const length = graphemes(segment.text).length;
        const position =
          at.offset < length
            ? segment.start + Math.round(((segment.end - segment.start) * at.offset) / length)
            : (document.segments[index + 1]?.start ?? segment.end);
        emitAll([{ type: "TextLocated", at, position }]);
        return { status: "accepted" };
      }

      if (command.type === "ExtractChunk") {
        const extracted = extractedSegments(document, { start: command.from, end: command.to });
        if (!extracted) return this.invoke({ ...command, type: "ReRecognizeSelection" });
      }

      if (command.type === "MoveChunkBoundary") {
        // コアと同じ範囲で動かす。文字は移さない。
        const index = document.chunks.findIndex((c) => c.id === command.chunkId);
        const total = document.audio?.totalSamples ?? 0;
        const range = chunkEdgeRange(
          document.chunks,
          document.segments,
          index,
          command.edge,
          RATE,
          total,
        );
        if (!range || command.to < range.limits[0] || command.to > range.limits[1]) {
          return {
            status: "rejected",
            code: "NoValidTime",
            message: "境界は隣のチャンクと音声の範囲の中に置いてください。",
          };
        }
        const chunks = document.chunks.map((c, i) => {
          if (i === index) return { ...c, [command.edge]: command.to };
          if (command.edge === "end" && i === index + 1 && c.start === range.at) {
            return { ...c, start: command.to };
          }
          if (command.edge === "start" && i === index - 1 && c.end === range.at) {
            return { ...c, end: command.to };
          }
          return c;
        });
        document = {
          ...document,
          chunks,
          docRevision: document.docRevision + 1,
        };
        markDirty();
        emitAll([
          {
            type: "DocumentSnapshot",
            document: cloneDocument(document),
          },
          { type: "StatusChanged", status: structuredClone(status) },
        ]);
        return { status: "accepted" };
      }

      const recoveryResult = handleRecoveryCommand(
        command,
        recoveryBundle,
        {
          emitAll,
          openFromRecovery: (recovery) => {
            const loaded = loadScenario("editing");
            document = cloneDocument(loaded.document);
            status = structuredClone(loaded.status);
            projectBundle.open = true;
            if (recovery.kind === "edits") {
              projectBundle.project = {
                ...projectBundle.project,
                path: recovery.projectPath ?? null,
                name: recovery.title ?? "復旧した編集",
                dirty: true,
                readOnly: undefined,
              };
            } else {
              projectBundle.project = {
                ...projectBundle.project,
                path: null,
                name: "復旧録音.vdoc",
                dirty: true,
                readOnly: undefined,
              };
            }
            emitAll(snapshot());
          },
        },
        projectBundle.project.dirty,
      );
      if (recoveryResult) return recoveryResult;

      if (command.type === "Undo") {
        const entry = undoStack.pop();
        if (!entry) {
          return {
            status: "rejected",
            code: "InvariantViolation",
            message: "取り消す操作がありません。",
          };
        }
        redoStack.push({
          document: cloneDocument(document),
          label: entry.label,
        });
        document = entry.document;
        markDirty();
        emitAll([
          { type: "DocumentSnapshot", document: cloneDocument(document) },
          undoEvent(),
          { type: "StatusChanged", status: structuredClone(status) },
        ]);
        return { status: "accepted" };
      }

      if (command.type === "Redo") {
        const entry = redoStack.pop();
        if (!entry) {
          return {
            status: "rejected",
            code: "InvariantViolation",
            message: "やり直す操作がありません。",
          };
        }
        undoStack.push({
          document: cloneDocument(document),
          label: entry.label,
        });
        document = entry.document;
        markDirty();
        emitAll([
          { type: "DocumentSnapshot", document: cloneDocument(document) },
          undoEvent(),
          { type: "StatusChanged", status: structuredClone(status) },
        ]);
        return { status: "accepted" };
      }

      if (command.type === "CommitSegmentEdit") {
        if (command.baseDocRevision !== document.docRevision) {
          return {
            status: "rejected",
            code: "StaleRevision",
            message: "文書が更新されています。最新の内容でやり直してください。",
          };
        }
        if (status.save.state === "saving") {
          return {
            status: "rejected",
            code: "Saving",
            message: "保存が終わるまで編集できません。",
          };
        }
        const segmentIds = opSegmentIds(command.ops);
        if (segmentIds.size !== 1) {
          return {
            status: "rejected",
            code: "InvariantViolation",
            message: "編集操作がありません。",
          };
        }
        const segmentId = [...segmentIds][0]!;
        return patchSegment(
          segmentId,
          (segment) => {
            const next = applyMarkedOps(
              segment.text,
              segment.paragraphStarts,
              segmentId,
              command.ops,
            );
            if (next === null) return null;
            const { text } = next;
            const starts = { paragraphStarts: startsField(next.starts) };
            // 印だけの変更は、本文を直したことにしない。
            if (text === segment.text) return { ...segment, ...starts };
            const speakerId = segment.speakerSpans[0]?.speakerId ?? null;
            return {
              ...segment,
              text,
              ...starts,
              paragraph: segment.paragraph || next.head ? true : undefined,
              editProtected: true,
              autoReplaced: undefined,
              suggestions: [],
              speakerSpans: speakerSpansForText(text, speakerId),
            };
          },
          command.ops.every((op) => op.kind === "paragraphs") ? "段落をつなげる" : "本文編集",
        );
      }

      if (command.type === "ApplySuggestion") {
        if (command.baseDocRevision !== document.docRevision) {
          return {
            status: "rejected",
            code: "StaleRevision",
            message: "文書が更新されています。最新の内容でやり直してください。",
          };
        }
        return patchSegment(
          command.segmentId,
          (segment) => {
            const suggestion = segment.suggestions.find(
              (s) => s.id === command.suggestionId,
            );
            if (!suggestion) return null;
            const parts = graphemes(segment.text);
            if (
              suggestion.from < 0 ||
              suggestion.to < suggestion.from ||
              suggestion.to > parts.length
            ) {
              return null;
            }
            const at = (offset: number) => ({ segmentId: segment.id, offset });
            const next = applyMarkedOps(segment.text, segment.paragraphStarts, segment.id, [
              {
                kind: "replace",
                range: { start: at(suggestion.from), end: at(suggestion.to) },
                text: suggestion.replacement,
              },
            ]);
            if (next === null) return null;
            const { text } = next;
            const speakerId = segment.speakerSpans[0]?.speakerId ?? null;
            return {
              ...segment,
              text,
              paragraphStarts: startsField(next.starts),
              editProtected: true,
              autoReplaced: undefined,
              suggestions: [],
              speakerSpans: speakerSpansForText(text, speakerId),
            };
          },
          "提案を適用",
        );
      }

      if (command.type === "DismissSuggestion") {
        const segment = document.segments.find(
          (s) => s.id === command.segmentId,
        );
        const target = segment?.suggestions.find(
          (s) => s.id === command.suggestionId,
        );
        if (!segment || !target) {
          return {
            status: "rejected",
            code: "UnknownItem",
            message: "提案が見つかりません。",
          };
        }
        return patchSegment(
          command.segmentId,
          (current) => {
            const remaining = current.suggestions.filter(
              (s) => !(s.from === target.from && s.to === target.to),
            );
            return { ...current, suggestions: remaining };
          },
          "提案を取り下げ",
        );
      }

      return {
        status: "rejected",
        code: "NotImplemented",
        message: `Mock では ${command.type} をまだ扱いません。`,
      };
          })();
      // 変更履歴（コアの history/changes.json の代わり）: 元に戻せる操作と元に戻す・やり直し。
      if (result.status !== "rejected" && document !== before) {
        const label =
          command.type === "Undo"
            ? `元に戻す: ${lastUndo ?? ""}`
            : command.type === "Redo"
              ? `やり直し: ${lastRedo ?? ""}`
              : undoStack.length > undoDepth ||
                  (undoStack.length === undoDepth && redoStack.length < redoDepth)
                ? (undoStack.at(-1)?.label ?? "編集")
                : null;
        if (label) changeLog.record(label, before.segments, document.segments);
      }
      return result;
    },
    subscribe(handler: (event: CoreEvent) => void): Unsubscribe {
      handlers.add(handler);
      const openEvents: CoreEvent[] = [...snapshot()];
      if (projectBundle.project.readOnly) {
        openEvents.push({
          type: "Notice",
          level: "warning",
          code: "readOnly",
          message:
            projectBundle.project.readOnly + " 名前を付けて保存すると編集できます。",
        });
      }
      emit(openEvents, [handler]);
      return () => handlers.delete(handler);
    },
    subscribeStream(handler: (event: StreamEvent) => void): Unsubscribe {
      streamHandlers.add(handler);
      return () => streamHandlers.delete(handler);
    },
  };
}
