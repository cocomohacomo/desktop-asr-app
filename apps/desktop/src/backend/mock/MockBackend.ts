// Mock Backend（UI担当）。Tauri なしでブラウザ・Storybook から画面を確認するための実装。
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
  type WaveformLane,
  type WaveformView,
} from "@desktop-asr/contract";
import type { Backend, Unsubscribe } from "../Backend.ts";
import { MOCK_FILE_ROOTS, mockListDirectory, mockWriteFile } from "./mockFs.ts";
import {
  advanceRunningBatch,
  batchSnapshotEvents,
  handleBatchCommand,
  initialBatchBundle,
} from "./batchOps.ts";
import { handleEditCommand } from "./editOps.ts";
import {
  handleProjectCommand,
  initialProjectBundle,
  markProjectDirty,
  projectSnapshotEvents,
} from "./projectOps.ts";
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
import { applyTextOps, graphemes, joinGraphemes } from "./textOps.ts";
import { amplitudeDbfs } from "../../app/inputLevel.ts";
import {
  handleInputDeviceCommand,
  type InputDeviceState,
} from "./inputDevices.ts";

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
    segmentId: null,
    rate: 1,
    volume: 1,
  };
}

function defaultWaveform(document: DocumentView, ready: boolean): WaveformView {
  const audio = document.audio;
  return {
    state: ready ? "ready" : "none",
    progress: ready
      ? { kind: "determinate", done: 1, total: 1 }
      : { kind: "none" },
    sampleRate: audio?.sampleRate ?? RATE,
    channels: audio?.channels ?? 1,
    frames: audio?.totalSamples ?? 0,
    blockFrames: 256,
    reason: null,
  };
}

function syntheticPeaks(buckets: number): WaveformLane {
  const min: number[] = [];
  const max: number[] = [];
  for (let i = 0; i < buckets; i += 1) {
    const phase = (i / Math.max(buckets, 1)) * Math.PI * 4;
    const amp = 0.2 + 0.55 * Math.abs(Math.sin(phase));
    min.push(-amp);
    max.push(amp);
  }
  return { min, max };
}

/** Mock で「既にある」とみなすパス（上書きの事前確認を試すため）。 */
export const MOCK_EXISTING_PATHS = [
  "C:/Users/mock/Documents/サンプル会議.vdoc",
];

export function createMockBackend(name: ScenarioName = "idle"): Backend {
  const scenario = loadScenario(name);
  let document = cloneDocument(scenario.document);
  let status: StatusView = structuredClone(scenario.status);
  let asrRecovery: AsrRecoveryCandidateView[] =
    name === "recoveries"
      ? [{ journalId: "journal-1", jobId: "job-1", generation: 3, lifecycle: "interrupted" }]
      : [];
  let playback = defaultPlayback();
  let waveform = defaultWaveform(
    document,
    name === "idle" ||
      name === "playback" ||
      name === "editing" ||
      name === "suggestions" ||
      name === "saveFailed" ||
      name === "leftovers" ||
      name === "batch" ||
      name === "rerecognition" ||
      name === "readOnly",
  );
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
    { type: "WaveformChanged", waveform: structuredClone(waveform) },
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
        message: "対象の発話がありません。",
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

  const startPlaybackStreams = () => {
    clearStreamTimers();
    const total = document.audio?.totalSamples ?? RATE * 60;
    streamTimers.push(
      setInterval(() => {
        const step = Math.floor((RATE / 10) * playback.rate);
        playbackPosition += step;
        const loop = document.segments.find((s) => s.id === playback.segmentId);
        if (loop && loop.end > loop.start) {
          const span = loop.end - loop.start;
          if (playbackPosition >= loop.end || playbackPosition < loop.start) {
            const into = playbackPosition - loop.start;
            playbackPosition = loop.start + ((into % span) + span) % span;
          }
        } else if (playbackPosition >= total) {
          playbackPosition = 0;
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
        projectBundle.project.readOnly + " 別名で保存すると編集できます。",
    };
  };

  return {
    kind: "mock",
    contractVersion: async () => CONTRACT_VERSION,
    // 「このアプリについて」の見本（プレビュー用）。
    appInfo: async () => ({
      version: "0.1.0",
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
    openRecorderWindow: async () => {
      window.open(
        `${window.location.pathname}?view=recorder#recording`,
        "desktop-asr-recorder",
        "popup,width=380,height=170",
      );
    },
    showMainWindow: async () => {
      window.opener?.focus();
    },
    closeRecorderWindow: async () => {
      window.close();
    },
    // タスクバーの代わりにタブの題で見せる。
    setTaskbarStatus: async ({ label }) => {
      window.document.title = label ? `${label} — Desktop ASR` : "Desktop ASR";
    },
    notify: async () => {},
    async invoke(command: Command): Promise<CommandResult> {
      if (command.type === "GetDocumentSnapshot") {
        emitAll(snapshot());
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
        return { status: "accepted" };
      }

      if (command.type === "StopRecording") {
        if (
          status.recording.state !== "recording" &&
          status.recording.state !== "starting"
        ) {
          return {
            status: "rejected",
            code: "InvariantViolation",
            message: "録音していません。",
          };
        }
        clearStreamTimers();
        const jobId = recordingJobId;
        emitAll([{ type: "PartialCleared", jobId }]);
        status = {
          ...idleStatus(),
          save: { state: "dirty", lastSavedAt: status.save.lastSavedAt },
        };
        waveform = defaultWaveform(document, true);
        emitAll([
          { type: "StatusChanged", status: structuredClone(status) },
          { type: "WaveformChanged", waveform: structuredClone(waveform) },
        ]);
        return { status: "accepted" };
      }

      if (command.type === "SetPlaybackMode") {
        playback = { ...playback, mode: command.mode };
        if (command.mode === "segmentLoop") {
          if (!playback.segmentId && document.segments[0]) {
            playback = {
              ...playback,
              segmentId: document.segments[0].id,
            };
            playbackPosition = document.segments[0].start;
          }
          startPlaybackStreams();
        } else {
          stopPlaybackStreams();
        }
        emitAll([
          {
            type: "PlaybackStateChanged",
            playback: structuredClone(playback),
          },
        ]);
        return { status: "accepted" };
      }

      if (command.type === "SetLoopSegment") {
        playback = { ...playback, segmentId: command.segmentId };
        const segment = document.segments.find(
          (s) => s.id === command.segmentId,
        );
        if (segment) playbackPosition = segment.start;
        emitAll([
          {
            type: "PlaybackStateChanged",
            playback: structuredClone(playback),
          },
        ]);
        emitStream({
          type: "PlaybackPosition",
          position: playbackPosition,
        });
        return { status: "accepted" };
      }

      if (command.type === "Seek") {
        playbackPosition = command.position;
        emitStream({
          type: "PlaybackPosition",
          position: playbackPosition,
        });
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

      if (command.type === "RequestWaveform") {
        const buckets = Math.max(1, Math.min(command.buckets, 8192));
        const lane = syntheticPeaks(buckets);
        const lanes = command.perChannel
          ? [lane, syntheticPeaks(buckets)]
          : [lane];
        waveform = {
          ...waveform,
          state: "ready",
          progress: { kind: "determinate", done: 1, total: 1 },
          frames: document.audio?.totalSamples ?? command.to,
          sampleRate: document.audio?.sampleRate ?? RATE,
          channels: document.audio?.channels ?? 1,
          reason: null,
        };
        emitAll([
          { type: "WaveformChanged", waveform: structuredClone(waveform) },
        ]);
        emitStream({
          type: "WaveformPeaks",
          requestId: command.requestId,
          from: command.from,
          to: command.to,
          lanes,
        });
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
          waveform = defaultWaveform(document, document.audio != null);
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
        command.type === "MoveChunkBoundary" ||
        command.type === "StartRecognition" ||
        command.type === "CommitSegmentEdit" ||
        command.type === "SplitSegment" ||
        command.type === "MergeSegments" ||
        command.type === "MoveSegmentBoundary" ||
        command.type === "MergeChunks" ||
        command.type === "AssignSpeaker" ||
        command.type === "CreateSpeaker" ||
        command.type === "RenameSpeaker" ||
        command.type === "MergeSpeakers" ||
        command.type === "DeleteSpeaker" ||
        command.type === "SetSpeakerRole" ||
        command.type === "ApplySuggestion" ||
        command.type === "DismissSuggestion" ||
        command.type === "Undo" ||
        command.type === "Redo"
      ) {
        const locked = rejectIfReadOnly();
        if (locked) return locked;
      }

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

      const editResult = handleEditCommand(command, {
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
      });
      if (editResult) return editResult;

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

      if (command.type === "MoveChunkBoundary") {
        const index = document.chunks.findIndex(
          (c) => c.id === command.chunkId,
        );
        const chunk = index >= 0 ? document.chunks[index] : undefined;
        const next = index >= 0 ? document.chunks[index + 1] : undefined;
        if (!chunk || !next) {
          return {
            status: "rejected",
            code: "ChunksNotAdjacent",
            message: "動かせる境界がありません。",
          };
        }
        if (command.to <= chunk.start + RATE || command.to >= next.end - RATE) {
          return {
            status: "rejected",
            code: "NoValidTime",
            message: "境界は 1 秒以上の余裕が必要です。",
          };
        }
        const chunks = [...document.chunks];
        chunks[index] = { ...chunk, end: command.to };
        chunks[index + 1] = { ...next, start: command.to };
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
        const segmentIds = new Set(
          command.ops.flatMap((op) => {
            if (op.kind === "insert") return [op.at.segmentId];
            return [op.range.start.segmentId, op.range.end.segmentId];
          }),
        );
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
            const text = applyTextOps(segment.text, segmentId, command.ops);
            if (text === null) return null;
            const speakerId = segment.speakerSpans[0]?.speakerId ?? null;
            return {
              ...segment,
              text,
              editProtected: true,
              autoReplaced: undefined,
              suggestions: [],
              speakerSpans: speakerSpansForText(text, speakerId),
            };
          },
          "本文編集",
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
            const text = joinGraphemes([
              ...parts.slice(0, suggestion.from),
              ...graphemes(suggestion.replacement),
              ...parts.slice(suggestion.to),
            ]);
            const speakerId = segment.speakerSpans[0]?.speakerId ?? null;
            return {
              ...segment,
              text,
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
            projectBundle.project.readOnly + " 別名で保存すると編集できます。",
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
