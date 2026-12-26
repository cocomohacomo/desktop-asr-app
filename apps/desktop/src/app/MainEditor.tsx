import { ExportDialog, type ExportChoice } from "../components/ExportDialog.tsx";
import { downloadBytes } from "./download.ts";
import type {
  ChangeRecordView,
  Command,
  CommandResult,
  LeftoverView,
  RecordingState,
  RecoveryView,
} from "@desktop-asr/contract";
import { Mic, Pause, PictureInPicture2, Play, Square } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type RefObject } from "react";
import type { Backend } from "../backend/index.ts";
import { AppHeader, toggleThemeMode, type HeaderSaveState } from "../components/AppHeader.tsx";
import { NoteDialog } from "../components/NoteDialog.tsx";
import { ChangeHistoryDialog } from "../components/ChangeHistoryDialog.tsx";
import { toChangeCsv } from "./changeHistory.ts";
import { getUiPrefs, updateUiPrefs, useUiPrefs } from "./uiPrefs.ts";
import { emptiedSegments, replaceOps } from "./replaceText.ts";
import { AsrSettingsPane } from "../components/AsrSettingsPane.tsx";
import { activeSource } from "../components/RecordingSourcePicker.tsx";
import { ShortcutBar } from "../components/ShortcutBar.tsx";
import { nextRecordingNote } from "./recordingStatus.ts";
import { loadLineHeight, saveLineHeight } from "./lineHeight.ts";
import { loadPartialRate, savePartialRate } from "./typewriter.ts";
import { loadPref, savePref } from "./localPref.ts";
import { saveTimelineZoom } from "./timelineView.ts";
import { nextInOrder, reviewQueues } from "./editAssist.ts";

import { SHOW_SPEAKERS_KEY } from "./displayPrefs.ts";
import { SettingsPanel } from "../components/SettingsPanel.tsx";
import { Button } from "../components/Button.tsx";
import { IconButton } from "../components/IconButton.tsx";
import { PlaybackControls } from "../components/PlaybackControls.tsx";
import { ReadOnlyBanner } from "../components/ReadOnlyBanner.tsx";
import { RecoverySummary } from "../components/RecoverySummary.tsx";
import { EXPORT_FORMATS, buildExport, clipboardText, speakerBlocks, toSpeakerText } from "./transcriptExport.ts";
import { AsrJobsBar } from "../components/AsrJobsBar.tsx";
import { RecognitionButton } from "../components/RecognitionButton.tsx";
import { StatusBar, type StatusBarProps } from "../components/StatusBar.tsx";
import { LeaderLines } from "../components/LeaderLines.tsx";
import { Timeline, type TimelineApi } from "../components/Timeline.tsx";
import { CaretMenu } from "../components/CaretMenu.tsx";
import { FindBar, matchRange } from "../components/FindBar.tsx";
import { CommandMenu } from "../components/CommandMenu.tsx";
import { SpeakerManager } from "../components/SpeakerManager.tsx";
import { VoiceprintDialog } from "../components/VoiceprintDialog.tsx";
import { voiceprintEnrollBlocker } from "./voiceprintEligibility.ts";
import { primarySpeakerLabel } from "./speakerText.ts";
import { findMatches, matchFrom, matchParts, stepMatch, type TextMatch } from "./findInText.ts";
import { buildParagraphs, segmentSpeakerKey } from "./paragraphs.ts";
import {
  planSpeakerRename,
  type SpeakerChange,
  type SpeakerRenamePlan,
} from "./speakerRename.ts";
import { ConfirmDialog } from "../components/ConfirmDialog.tsx";
import { ProjectInfoDialog } from "../components/ProjectInfoDialog.tsx";
import { emptyMetadata, projectFacts } from "./projectMetadata.ts";
import {
  hasLoopPoints,
  nextLoopMode,
  segmentAt,
} from "./playbackMode.ts";
import {
  Transcript,
  type HistoryDirection,
  type TranscriptApi,
} from "../components/Transcript.tsx";
import { loadTimelineZoom } from "./timelineView.ts";
import {
  editorStateLabel,
  nextSaveBanner,
  SAVE_BANNER_TEXT,
  type SaveBanner,
  type SaveSnapshot,
} from "./editorState.ts";
import { formatClock, formatShort } from "./format.ts";
import type { BodySelection } from "./documentSelection.ts";
import { graphemeSlice } from "./textOffsets.ts";
import type { NoticeAction } from "./noticeGuide.ts";
import { ShortcutBindingsContext } from "./shortcutHints.tsx";
import transcriptStyles from "../components/Transcript.module.css";
import styles from "./MainEditor.module.css";
import { decideEditKey } from "./editKeyPolicy.ts";
import {
  keysLabel,
  resolveBindings,
  isBrowserKey,
  isCleanSegmentTarget,
  isRedoableTarget,
  isCommandCombo,
  isTypingTarget,
  shortcutActionFromEvent,
  speakerDigitFromEvent,
  type ShortcutAction,
} from "./keyboardShortcuts.ts";
import type { DocumentSession } from "./useDocumentSession.ts";
import {
  type StreamStore,
  useStreamStore,
  useStreamValue,
} from "./useStreamVisuals.ts";

export interface MainEditorProps {
  backend: Backend;
  /** 設定の書き出し・取り込みの保存先を選ぶ。 */
  askPath?: (kind: "exportSettings" | "importSettings") => Promise<string | null>;
  /** 書き出し先を選ぶ（書き込める Backend のとき）。 */
  askExportPath?: (
    suggested: string,
    filter: { label: string; extensions: readonly string[] },
  ) => Promise<string | null>;
  session: DocumentSession;
  versionNote?: string;
  onSave: () => void;
  onSaveAs: () => void;
  onGoHome: () => void;
  onOpenLibraries: (tab: "voiceprints" | "dictionaries" | "settings") => void;
  leftovers: LeftoverView[];
  recoveries: RecoveryView[];
  /** 増えるたびに設定のパネルを開く（知らせの「認識設定を開く」, C1）。 */
  asrSettingsRequest?: number;
  /** 録音を始める（内容のある文書なら、保存の確認をしてから新しい文書で始める）。 */
  onStartRecording?: () => void;
  /** 本文の未確定の入力をすべて確定する関数の置き場（保存・終了・画面の移動の前に使う）。 */
  commitDraftsRef: RefObject<(() => Promise<boolean>) | null>;
}

/** 段落の分かれ目だけが要る所で使う（話者名は見ない）。 */
const NO_NAMES: ReadonlyMap<string, string> = new Map();

/**
 * APP-01〜07 Main Editor（v3.0: ヘッダー・縦タイムライン・引出線・段落の本文・ステータスバー）。
 */
export function MainEditor({
  backend,
  askPath,
  askExportPath,
  session,
  versionNote = "",
  onSave,
  onSaveAs,
  onGoHome,
  onOpenLibraries,
  leftovers,
  recoveries,
  asrSettingsRequest = 0,
  onStartRecording,
  commitDraftsRef,
}: MainEditorProps) {
  // 再生位置・入力レベルは使う部品だけが購読する（毎フレームの全体再描画を避ける）。
  const stream = useStreamStore(backend);
  // 認識設定と情報は右上の歯車のメニュー（設定のパネル）にまとめる。
  const [settingsOpen, setSettingsOpen] = useState(false);
  // 知らせの「認識設定を開く」（C1）: 設定のパネルを開く。
  useEffect(() => {
    if (asrSettingsRequest) setSettingsOpen(true);
  }, [asrSettingsRequest]);
  const runNoticeAction = (action: NoticeAction) => {
    if (action === "saveAs") onSaveAs();
    else if (action === "openAsrSettings") setSettingsOpen(true);
    else onOpenLibraries("settings");
  };
  /** 本文で選んだ発話（段落頭の名前で選ぶ。操作は段階 7 でショートカットへ）。 */
  const [selectedSegments, setSelectedSegments] = useState<
    ReadonlySet<string>
  >(() => new Set());
  // 「本文に話者を表示」は Ctrl+Space のメニューで切り替える。
  const [showSpeakers, setShowSpeakers] = useState(
    () => loadPref(SHOW_SPEAKERS_KEY) !== "0",
  );
  const [timelineZoom, setTimelineZoom] = useState(loadTimelineZoom);
  const timelineApi = useRef<TimelineApi | null>(null);
  /** キャレット位置のコマンドメニュー（Ctrl+Space）。 */
  const [caretMenu, setCaretMenu] = useState<{
    x: number;
    y: number;
    segmentIds: string[];
  } | null>(null);
  /** メニューを開く前の本文の選択（閉じたら戻す）。 */
  const savedRange = useRef<BodySelection | null>(null);
  const [speakerManagerOpen, setSpeakerManagerOpen] = useState(false);
  /** メニューから開く確認（結合・声紋登録）。メニューを閉じても残す。 */
  const [confirmMerge, setConfirmMerge] = useState<string[] | null>(null);
  const [pendingVoiceprint, setPendingVoiceprint] = useState<{
    segmentId: string;
    displayName: string;
  } | null>(null);
  /** 名前欄を開く依頼（F2）と、一括で変えるかの確認。 */
  const [nameEditRequest, setNameEditRequest] = useState<{
    segmentId: string;
    nonce: number;
  } | null>(null);
  const [pendingRename, setPendingRename] = useState<{
    plan: Extract<SpeakerRenamePlan, { kind: "ask" }>;
    segmentIds: string[];
  } | null>(null);
  /** 本文内の検索（Ctrl+F）。 */
  const [find, setFind] = useState<{ open: boolean; query: string; index: number }>(
    { open: false, query: "", index: -1 },
  );
  /** 検索の一致の一覧を開いているか（ヘッダーの検索ボタン・Ctrl+Shift+F で開く）。 */
  const [findList, setFindList] = useState(false);
  const findInputRef = useRef<HTMLInputElement>(null);
  /** 置換（Ctrl+H）。 */
  const [replace, setReplace] = useState({ open: false, text: "", register: false });
  /** 見出し・メモを編集している発話。 */
  const [noteFor, setNoteFor] = useState<string | null>(null);
  /** 変更履歴のダイアログ（segmentId が null なら全体）。 */
  const [historyFor, setHistoryFor] = useState<{ segmentId: string | null } | null>(null);
  const openHistory = (segmentId: string | null) => {
    setHistoryFor({ segmentId });
    void session.run({ type: "GetChangeHistory", segmentId });
  };
  const exportHistoryCsv = async (records: ChangeRecordView[]) => {
    const title = (session.project?.name ?? "無題").replace(/\.vdoc$/i, "");
    const fileName = `${title}_変更履歴.csv`;
    const data = new TextEncoder().encode(toChangeCsv(records));
    if (backend.writeFile && askExportPath) {
      const path = await askExportPath(fileName, { label: "CSV", extensions: ["csv"] });
      if (!path) return;
      try {
        await backend.writeFile(path, data);
        session.notify(`変更履歴を書き出しました: ${path}`);
      } catch {
        session.notify("書き出せませんでした", "error");
      }
      return;
    }
    downloadBytes(fileName, data, "text/csv");
    session.notify(`変更履歴をダウンロードしました: ${fileName}`);
  };
  const uiPrefs = useUiPrefs();
  // 開いたプロジェクトに中断された認識が残っていないか、コアに確かめる（復旧候補の一覧が届く）。
  const projectKey = session.project?.path ?? (session.document ? "unsaved" : null);
  useEffect(() => {
    if (!projectKey) return;
    void session.run({ type: "RefreshAsrRecoveryCandidates" });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [projectKey]);
  const timelineScrollRef = useRef<HTMLDivElement>(null);
  /** 本文のその発話へ移る（同じ発話へ続けて移るときも scrollIntoView させる）。 */
  const jumpToSegment = (segmentId: string) => {
    setFocusSegmentId(null);
    queueMicrotask(() => setFocusSegmentId(segmentId));
  };
  const [focusSegmentId, setFocusSegmentId] = useState<string | null>(null);
  const [activeSegmentId, setActiveSegmentId] = useState<string | null>(null);
  const [showShortcuts, setShowShortcuts] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const [infoOpen, setInfoOpen] = useState(false);
  /** 書き出し: 文字起こしを形式に直し、保存先へ書く（書けない Backend はブラウザのダウンロード）。 */
  const runExport = async ({ format, options }: ExportChoice) => {
    setExportOpen(false);
    const doc = session.document;
    if (!doc) return;
    const meta = EXPORT_FORMATS.find((f) => f.format === format)!;
    const title = session.project?.name ?? "無題";
    const fileName = `${title.replace(/\.vdoc$/i, "")}.${meta.ext}`;
    if (format === "wav") {
      // 音声はコアが原本から書く（別スレッド。終わると知らせが届く）。
      const path = await askExportPath?.(fileName, { label: meta.label, extensions: [meta.ext] });
      if (path) void session.run({ type: "ExportAudio", path });
      return;
    }
    const data = buildExport(format, {
      title,
      segments: doc.segments,
      names: new Map(doc.speakers.map((s) => [s.id, s.name] as const)),
      rate: doc.audio?.sampleRate ?? 16_000,
      options,
      subtitle: getUiPrefs().subtitle,
    });
    if (backend.writeFile && askExportPath) {
      const path = await askExportPath(fileName, { label: meta.label, extensions: [meta.ext] });
      if (!path) return;
      try {
        await backend.writeFile(path, data);
        session.notify(`${meta.label}を書き出しました: ${path}`);
      } catch {
        session.notify("書き出せませんでした", "error");
      }
      return;
    }
    downloadBytes(fileName, data, meta.mime);
    session.notify(`${meta.label}をダウンロードしました: ${fileName}`);
  };
  const [partialRate, setPartialRate] = useState(loadPartialRate);
  const [lineHeight, setLineHeight] = useState(loadLineHeight);
  const [recordingNote, setRecordingNote] = useState<string | null>(null);
  const recordingState = session.status?.recording.state ?? null;
  const previousRecording = useRef<RecordingState | null>(null);
  useEffect(() => {
    setRecordingNote((current) =>
      nextRecordingNote(previousRecording.current, recordingState, current),
    );
    previousRecording.current = recordingState;
  }, [recordingState]);
  const bindings = useMemo(
    () => resolveBindings(session.keyBindings),
    [session.keyBindings],
  );
  const [editingDraft, setEditingDraft] = useState(false);
  /** 本文の選択・履歴の操作（Transcript が渡す）。 */
  const textApi = useRef<TranscriptApi | null>(null);
  const runHistory = (direction: HistoryDirection) => textApi.current?.history(direction);
  /** 発話を対象にする操作。打っている途中の文字を先に文書へ入れ、最新の版に対して送る。 */
  const runOnText = async (
    command: Extract<Command, { baseDocRevision: number }>,
  ): Promise<CommandResult> => {
    if (commitDraftsRef.current && !(await commitDraftsRef.current())) {
      return { status: "rejected", code: "PendingEdit", message: "入力を文書に入れられませんでした" };
    }
    const baseDocRevision = latestDocument.current?.docRevision ?? command.baseDocRevision;
    return session.run({ ...command, baseDocRevision });
  };
  const [saveBanner, setSaveBanner] = useState<SaveBanner | null>(null);
  const previousSave = useRef<SaveSnapshot | undefined>(undefined);
  const saveState = session.status?.save.state;
  const lastSavedAt = session.status?.save.lastSavedAt;
  useEffect(() => {
    if (saveState === undefined) return;
    // 失敗の理由は保存状態と同じ更新で届く（前回の失敗の通知と取り違えない, R-14）。
    const failureReason = session.status?.save.failure?.message ?? null;
    const next = { state: saveState, lastSavedAt };
    setSaveBanner((current) =>
      nextSaveBanner(
        current,
        previousSave.current,
        next,
        failureReason,
      ),
    );
    previousSave.current = next;
  }, [saveState, lastSavedAt, session.status?.save.failure?.message]);
  // 一時停止中も録音の扱い（取り込み・認識はできない）。
  const paused = recordingState === "paused";
  // マイクを失って開き直している間は再開できない（開けたら音で自動再開）。
  const waitingDevice =
    session.status?.recording.autoResume === "waitingForDevice";
  const recording = recordingState === "recording" || paused;
  const hasContent = (session.document?.segments.length ?? 0) > 0;
  const saving = session.status?.save.state === "saving";
  // 停止・取り消しの途中も、終わるまでは次の認識・録音を始められない。
  const asrRunning =
    session.status?.asr.state === "running" ||
    session.status?.asr.state === "cancelling";
  const engineUnavailable = session.status?.engines.live === "error";
  const engineUnavailableReason =
    session.status?.issues.find((i) => i.code === "asrUnavailable")?.message ??
    "認識エンジンが使えません";
  const readOnly = Boolean(session.project?.readOnly);
  const projectName = `${session.project?.name ?? "無題"}${versionNote}`;
  const hasAudio = Boolean(session.document?.audio);

  // ウィンドウのショートカット（v3.0 §5）。処理は描画ごとに最新へ差し替える（commandsRef）。
  const commandsRef = useRef<(event: KeyboardEvent) => void>(() => {});
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => commandsRef.current(event);
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);


  const playing = session.playback?.mode === "playing";
  const recognitionDisabledReason = readOnly
    ? (session.project?.readOnly ?? "読み取り専用です")
    : engineUnavailable
      ? engineUnavailableReason
      : asrRunning
        ? "認識中です"
        : recording
          ? "録音中です"
          : saving
            ? "保存中です"
            : !hasAudio
              ? "音声がありません（先に取り込むか録音してください）"
              : undefined;

  const headerActions = (
    <>
      <IconButton
        icon={recording ? Square : Mic}
        label={
          recording
            ? "録音を止める（止めた後は新しい文書で録音します。続けて録るには一時停止）"
            : `${hasContent ? "新しい文書で" : ""}録音を始める（${
                activeSource(session.inputDevices).kind === "loopback"
                  ? "PC の音"
                  : "マイク"
              }）`
        }
        outlined
        tone="recording"
        pressed={recording}
        disabled={readOnly || (!recording && (asrRunning || saving))}
        onClick={() => {
          if (recording) void session.run({ type: "StopRecording" });
          else if (onStartRecording) onStartRecording();
          else void session.run({ type: "StartRecording" });
        }}
      />
      {recording && (
        <IconButton
          icon={paused ? Play : Pause}
          label={paused ? "録音を再開する" : "録音を一時停止する"}
          outlined
          tone="recording"
          pressed={paused}
          disabled={paused && waitingDevice}
          onClick={() =>
            void session.run({
              type: paused ? "ResumeRecording" : "PauseRecording",
            })
          }
        />
      )}
      {backend.openRecorderWindow && (
        <IconButton
          icon={PictureInPicture2}
          label="録音のミニウィンドウを開く（常に手前に表示）"
          onClick={() => void backend.openRecorderWindow?.()}
        />
      )}
      <RecognitionButton
        asr={session.status?.asr}
        disabledReason={recognitionDisabledReason}
        startKeys={keysLabel(bindings, "startRecognition")}
        onCommand={session.run}
      />
      <PlaybackControls
        playback={session.playback}
        onCommand={session.run}
        onTogglePlay={() => togglePlay()}
        onSeekBy={(seconds) => seekBy(seconds)}
        onSetPoint={(point) => void setLoopPoint(point)}
        sampleRate={session.document?.audio?.sampleRate ?? 16_000}
        disabled={!hasAudio}
        keys={{
          play: bindings.togglePlayback[0],
          loop: bindings.cyclePlaybackMode[0],
          back: bindings.seekBack[0],
          forward: bindings.seekForward[0],
          a: bindings.setLoopA[0],
          b: bindings.setLoopB[0],
        }}
      />
    </>
  );

  const saveStateView: HeaderSaveState =
    session.status?.save.state === "saving"
      ? "saving"
      : session.status?.save.state === "failed"
        ? "failed"
        : session.status?.save.state === "dirty" || editingDraft
          ? "dirty"
          : "saved";
  const segments = session.document?.segments ?? [];
  const reviewIds = useMemo(() => {
    const queues = reviewQueues(segments);
    const ids = new Set(Object.values(queues).flat());
    return segments.filter((s) => ids.has(s.id)).map((s) => s.id);
  }, [segments]);
  const goNextReview = () => {
    const next = nextInOrder(
      segments.map((s) => s.id),
      reviewIds,
      activeSegmentId,
    );
    if (next) {
      jumpToSegment(next);
      setActiveSegmentId(next);
    }
  };

  const goPrevReview = () => {
    const order = segments.map((s) => s.id).reverse();
    const prev = nextInOrder(order, [...reviewIds].reverse(), activeSegmentId);
    if (prev) {
      jumpToSegment(prev);
      setActiveSegmentId(prev);
    }
  };

  // ---- ショートカットの対象と操作（段階 7）----
  /** 対象の発話: 本文の範囲選択 → 段落名で選んだ発話 → キャレットの発話。 */
  const targetSegmentIds = (): string[] => {
    const selection = window.getSelection();
    if (selection && selection.rangeCount > 0 && !selection.isCollapsed) {
      const range = selection.getRangeAt(0);
      const hit = [
        ...window.document.querySelectorAll<HTMLElement>("[data-segment]"),
      ]
        .filter((el) => range.intersectsNode(el))
        .map((el) => el.dataset.segment ?? "")
        .filter(Boolean);
      if (hit.length > 0) return hit;
    }
    if (selectedSegments.size > 0) {
      return segments.filter((s) => selectedSegments.has(s.id)).map((s) => s.id);
    }
    return activeSegmentId ? [activeSegmentId] : [];
  };

  const latestDocument = useRef(session.document);
  latestDocument.current = session.document;
  const assignSpeaker = (segmentIds: string[], speakerId: string | null) => {
    const doc = latestDocument.current;
    if (!doc || readOnly || saving || segmentIds.length === 0) return;
    void runOnText({
      type: "AssignSpeaker",
      baseDocRevision: doc.docRevision,
      target: { kind: "segments", segmentIds },
      speakerId,
    });
  };

  const createAndAssign = async (segmentIds: string[], name: string) => {
    const created = await session.run({ type: "CreateSpeaker", name });
    if (created.status === "rejected") return;
    // 作った話者の id は文書の更新で届く。
    for (let i = 0; i < 20; i += 1) {
      const found = latestDocument.current?.speakers.findLast(
        (s) => s.name === name,
      );
      if (found) {
        assignSpeaker(segmentIds, found.id);
        return;
      }
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
  };

  /** 名前欄での話者変更を送る（v3.0 §3.2）。 */
  const applySpeakerChange = (segmentIds: string[], change: SpeakerChange) => {
    const doc = latestDocument.current;
    if (!doc || readOnly || saving) return;
    if (change.type === "assign") assignSpeaker(segmentIds, change.speakerId);
    else if (change.type === "createAssign") void createAndAssign(segmentIds, change.name);
    else if (change.type === "rename") {
      void session.run({ type: "RenameSpeaker", speakerId: change.speakerId, name: change.name });
    } else {
      void runOnText({
        type: "MergeSpeakers",
        baseDocRevision: doc.docRevision,
        sourceId: change.sourceId,
        targetId: change.targetId,
      });
    }
  };
  /** 本文を離れて開く操作（見出し・メモ、境界の調整）の前の選択。閉じたら戻す。 */
  const leftAt = useRef<BodySelection | null>(null);
  const leaveText = () => {
    leftAt.current = textApi.current?.selection() ?? null;
  };
  const returnToText = (segmentId: string | null) => {
    const selection = leftAt.current;
    leftAt.current = null;
    if (selection && (!segmentId || selection.focus.segmentId === segmentId)) {
      queueMicrotask(() => textApi.current?.select(selection));
    } else if (segmentId) queueMicrotask(() => jumpToSegment(segmentId));
  };
  /** 確認のあと本文へ戻る（段落の先頭の発話へキャレット）。 */
  const backToText = (segmentId: string | undefined) => {
    if (!segmentId) return;
    jumpToSegment(segmentId);
    setActiveSegmentId(segmentId);
  };
  const renameParagraph = (
    segmentIds: string[],
    original: string | null | "mixed",
    name: string,
  ) => {
    const doc = latestDocument.current;
    if (!doc) return;
    const plan = planSpeakerRename({
      speakers: doc.speakers,
      segments: doc.segments,
      paragraphIds: segmentIds,
      original,
      name,
    });
    if (plan.kind === "apply") applySpeakerChange(segmentIds, plan.change);
    else if (plan.kind === "ask") setPendingRename({ plan, segmentIds });
  };

  /** その発話の先頭から再生する（ループのしかたはそのまま）。 */
  const playFromSegment = async (segmentId: string | null) => {
    const segment = segments.find((s) => s.id === segmentId) ?? segments[0];
    if (!segment || !hasAudio) return;
    const loop = await session.run({ type: "SetLoopSegment", segmentId: segment.id });
    if (loop.status === "rejected") return;
    await session.run({ type: "Seek", position: segment.start });
    if (session.playback?.mode !== "playing") {
      await session.run({ type: "SetPlaybackMode", mode: "playing" });
    }
  };

  const openCaretMenu = () => {
    const selection = window.getSelection();
    const range =
      selection && selection.rangeCount > 0 ? selection.getRangeAt(0) : null;
    savedRange.current = textApi.current?.selection() ?? null;
    let rect = range?.getBoundingClientRect();
    if (!rect || (rect.width === 0 && rect.height === 0)) {
      const host = activeSegmentId
        ? window.document.getElementById(`segment-${activeSegmentId}`)
        : null;
      rect = host?.getBoundingClientRect() ?? new DOMRect(240, 120, 0, 0);
    }
    setCaretMenu({
      x: rect.left,
      y: rect.bottom,
      segmentIds: targetSegmentIds(),
    });
  };

  /** メニューから開いた確認を閉じたあと、本文の選択に戻す。 */
  const resumeText = () => {
    const range = savedRange.current;
    savedRange.current = null;
    queueMicrotask(() => restoreRange(range));
  };

  /** メニューを閉じて本文の選択に戻す。 */
  const closeCaretMenu = () => {
    setCaretMenu(null);
    const range = savedRange.current;
    savedRange.current = null;
    queueMicrotask(() => restoreRange(range));
  };

  const paragraphs = useMemo(() => buildParagraphs(segments, NO_NAMES), [segments]);
  const findMatchesList = useMemo(
    () => (find.open ? findMatches(paragraphs, find.query) : []),
    [find.open, find.query, paragraphs],
  );
  const findResults = useMemo(() => {
    if (!findList) return [];
    const byId = new Map(segments.map((seg) => [seg.id, seg]));
    const rate = session.document?.audio?.sampleRate ?? 16_000;
    return findMatchesList.map((m) => {
      const seg = byId.get(m.segmentId);
      const text = seg?.text ?? "";
      return {
        time: seg ? formatShort(seg.start, rate) : "",
        before: graphemeSlice(text, Math.max(0, m.from - 12), m.from),
        hit: matchParts(m)
          .map((part) => (byId.get(part.segmentId)?.text ?? "").slice(part.from, part.to))
          .join(""),
        after: m.rest ? "" : graphemeSlice(text, m.to, m.to + 24),
      };
    });
  }, [findList, findMatchesList, segments, session.document?.audio?.sampleRate]);
  /** 検索を始めた所の本文の選択（一致を選ばずに閉じたら戻す。最初の一致はここから探す）。 */
  const findOrigin = useRef<BodySelection | null>(null);
  const restoreRange = (selection: BodySelection | null) => {
    if (selection) textApi.current?.select(selection);
  };
  const segmentOrder = useMemo(() => segments.map((s) => s.id), [segments]);
  const selectionOf = (match: TextMatch): BodySelection => {
    const last = matchParts(match).at(-1)!;
    return {
      anchor: { segmentId: match.segmentId, codeUnit: match.from },
      focus: { segmentId: last.segmentId, codeUnit: last.to },
    };
  };
  /** 選択の、本文で前にある方の端。 */
  const startOf = ({ anchor, focus }: BodySelection) => {
    const a = segmentOrder.indexOf(anchor.segmentId);
    const f = segmentOrder.indexOf(focus.segmentId);
    return a < f || (a === f && anchor.codeUnit <= focus.codeUnit) ? anchor : focus;
  };
  /** 一致が見えていなければ、本文の中央へ送る。 */
  const revealMatch = (match: TextMatch) => {
    const body = window.document.querySelector("[data-transcript-body]")?.getBoundingClientRect();
    const rect = matchRange(match)?.getBoundingClientRect();
    if (body && rect && rect.top >= body.top && rect.bottom <= body.bottom) return;
    window.document
      .getElementById(`segment-${match.segmentId}`)
      ?.scrollIntoView({ block: "center" });
  };
  const showMatch = (index: number) => {
    setFind((f) => ({ ...f, index }));
    const match = findMatchesList[index];
    if (match) revealMatch(match);
  };
  // 検索語が変わったら、検索を始めた所から見て最初の一致を「いまの一致」にする。
  // 置換で一致が減ったら、続きの一致を見せる。
  useEffect(() => {
    if (!find.open || findMatchesList.length === 0) return;
    if (find.index < 0 || find.index >= findMatchesList.length) {
      const origin = findOrigin.current;
      const index =
        find.index < 0 && origin ? matchFrom(findMatchesList, segmentOrder, startOf(origin)) : 0;
      setFind((f) => ({ ...f, index }));
      return;
    }
    // 本文を直している間は画面を動かさない。
    if (window.document.activeElement?.closest("[role=search]")) {
      revealMatch(findMatchesList[find.index]!);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [find.open, find.index, findMatchesList]);
  const stepFind = (direction: 1 | -1) => {
    if (find.query === "") {
      openFind();
      return;
    }
    // 閉じていても続きを探せる。
    const matches = find.open ? findMatchesList : findMatches(paragraphs, find.query);
    if (!find.open) setFind((f) => ({ ...f, open: true }));
    const inBody = window.document.activeElement?.closest("[data-transcript-body]");
    const caret = inBody ? textApi.current?.selection() : null;
    if (!caret) {
      const next = stepMatch(matches, find.index, direction, segmentOrder, activeSegmentId);
      if (next >= 0) showMatch(next);
      return;
    }
    // 本文から F3: キャレットの次・前の一致を本文で選ぶ。
    const start = startOf(caret);
    const collapsed =
      caret.anchor.segmentId === caret.focus.segmentId &&
      caret.anchor.codeUnit === caret.focus.codeUnit;
    let next = matchFrom(matches, segmentOrder, start, direction);
    const hit = matches[next];
    if (
      direction === 1 &&
      !collapsed &&
      hit?.segmentId === start.segmentId &&
      hit.from === start.codeUnit
    ) {
      next = (next + 1) % matches.length;
    }
    const match = matches[next];
    if (!match) return;
    setFind((f) => ({ ...f, index: next }));
    textApi.current?.select(selectionOf(match));
  };
  /** 検索・置換の欄へフォーカスを移す依頼（描き終わってから移す）。 */
  const [findFocus, setFindFocus] = useState<{ field: "find" | "replace" } | null>(null);
  useEffect(() => {
    if (!findFocus) return;
    const replaceInput = window.document.querySelector<HTMLInputElement>("[data-replace-input]");
    const target =
      findFocus.field === "replace" && replaceInput && !replaceInput.disabled
        ? replaceInput
        : findInputRef.current;
    target?.focus();
    target?.select();
  }, [findFocus]);
  /**
   * 検索バーを開く。開いているときも、本文で選んでいる文字を検索欄に入れる。
   * 置換なら、検索する文字が決まっていれば置換後の欄へ移る。
   */
  const openFind = (withReplace = false) => {
    // 検索バーの中で押したときは、入れてある文字を変えない。
    const inBar = window.document.activeElement?.closest("[role=search]");
    const selected = inBar ? null : textApi.current?.selection();
    if (selected) findOrigin.current = selected;
    const text = selected && selected.text.length <= 200 ? selected.text : "";
    const query = text || find.query;
    setFind((f) => ({ open: true, query, index: inBar ? f.index : -1 }));
    if (withReplace) setReplace((r) => ({ ...r, open: true }));
    setFindFocus({ field: withReplace && query !== "" ? "replace" : "find" });
  };
  const closeFind = (select: boolean) => {
    const match = findMatchesList[find.index];
    const origin = findOrigin.current;
    findOrigin.current = null;
    setFind((f) => ({ ...f, open: false }));
    if (select && match) textApi.current?.select(selectionOf(match));
    else restoreRange(origin);
  };

  /** 発話たちの話者（そろっていれば その id、未割当は null、ばらばらなら "mixed"）。 */
  const currentSpeakerOf = (segmentIds: readonly string[]) => {
    const keys = new Set(
      segments
        .filter((s) => segmentIds.includes(s.id))
        .map((s) => segmentSpeakerKey(s)),
    );
    return keys.size === 1 ? [...keys][0]! : "mixed";
  };

  // ---- 校正済み・見出しメモ・全文コピー・置換・聞き直し（C12）----
  const proofread = useMemo(() => {
    const done = segments.filter((s) => s.reviewed).length;
    return { done, total: segments.length };
  }, [segments]);
  const unproofedIds = useMemo(
    () => segments.filter((s) => !s.reviewed).map((s) => s.id),
    [segments],
  );
  const goUnproofed = (direction: 1 | -1, from: string | null = activeSegmentId) => {
    const order = segments.map((s) => s.id);
    const next =
      direction === 1
        ? nextInOrder(order, unproofedIds, from)
        : nextInOrder([...order].reverse(), [...unproofedIds].reverse(), from);
    if (next) {
      jumpToSegment(next);
      setActiveSegmentId(next);
    } else if (unproofedIds.length === 0 && segments.length > 0) {
      session.notify("すべての発話が校正済みです");
    }
  };
  const toggleProofread = (ids: string[] = targetSegmentIds()) => {
    const doc = latestDocument.current;
    if (!doc || readOnly || saving || ids.length === 0) return;
    const targets = doc.segments.filter((s) => ids.includes(s.id));
    const reviewed = !targets.every((s) => s.reviewed);
    void runOnText({ type: "SetSegmentsReviewed", baseDocRevision: doc.docRevision, segmentIds: ids, reviewed })
      .then((result) => {
        // 印をつけたら次の未校正へ進む（範囲選択のときは最後の発話の次）。
        if (result.status !== "rejected" && reviewed && ids.length === 1) {
          goUnproofed(1, ids.at(-1) ?? null);
        }
      });
  };
  const saveNote = (segmentId: string, heading: string, note: string) => {
    const doc = latestDocument.current;
    setNoteFor(null);
    if (!doc) return;
    void runOnText({
      type: "SetSegmentNote",
      baseDocRevision: doc.docRevision,
      segmentId,
      heading: heading.trim() || null,
      note: note.trim() || null,
    });
    returnToText(segmentId);
  };
  const copyAll = () => {
    const doc = latestDocument.current;
    if (!doc) return;
    const names = new Map(doc.speakers.map((s) => [s.id, s.name] as const));
    const text = clipboardText(doc.segments, names, doc.audio?.sampleRate ?? 16_000, getUiPrefs().copy);
    void navigator.clipboard?.writeText(text).then(
      () => session.notify(`全文をコピーしました（${doc.segments.length} 発話）`),
      () => session.notify("クリップボードに書けませんでした", "error"),
    );
  };
  const replaceBlocked = readOnly ? "読み取り専用です" : saving ? "保存中です" : null;
  /** 置き換える前に、置換後の語を辞書へ（誤記を別名に）足す。 */
  const registerReplacement = async () => {
    if (!replace.register || replace.text.trim() === "" || find.query.trim() === "") return;
    const dictionaryId =
      session.dictionaries.find((d) => !d.common)?.id ?? session.dictionaries[0]?.id;
    if (!dictionaryId) return;
    await session.run({
      type: "AddDictionaryTerm",
      dictionaryId,
      term: replace.text.trim(),
      alias: find.query.trim(),
    });
  };
  const commitReplace = async (matches: typeof findMatchesList) => {
    const doc = latestDocument.current;
    if (!doc || replaceBlocked) return false;
    const locked = new Set(doc.segments.filter((s) => s.locked).map((s) => s.id));
    const free = (m: TextMatch, blocked: ReadonlySet<string>) =>
      matchParts(m).every((part) => !blocked.has(part.segmentId));
    let usable = matches.filter((m) => free(m, locked));
    const emptied = new Set(emptiedSegments(doc.segments, usable, replace.text));
    usable = usable.filter((m) => free(m, emptied));
    const skipped = matches.length - usable.length;
    const ops = replaceOps(doc.segments, usable, replace.text);
    if (ops.length === 0) {
      if (skipped > 0) session.notify("再認識中か、本文が空になる発話は置換できません", "warning");
      return false;
    }
    await registerReplacement();
    const base = latestDocument.current?.docRevision ?? doc.docRevision;
    const result = await session.run({ type: "ReplaceInSegments", baseDocRevision: base, ops });
    if (result.status === "rejected") return false;
    // 続けて Enter を押しても、置き換えた後の本文の一致に対して行う。
    for (let i = 0; i < 50 && latestDocument.current?.docRevision === base; i += 1) {
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    if (skipped > 0) session.notify(`${skipped} 件は置換できませんでした（再認識中か、本文が空になります）`, "warning");
    return true;
  };
  const replacing = useRef(false);
  const replaceOne = async () => {
    if (replacing.current) return;
    replacing.current = true;
    await replaceCurrent().finally(() => {
      replacing.current = false;
    });
  };
  const replaceCurrent = async () => {
    const match = findMatchesList[find.index];
    if (!match) {
      stepFind(1);
      return;
    }
    const at = find.index;
    if (!(await commitReplace([match]))) return;
    // 置換後の語に検索語が含まれるときは、置き換えた語をもう一度選ばないよう次へ。
    const again = findMatches([{ segments: [{ id: "", text: replace.text }] }], find.query).length;
    setFind((f) => ({ ...f, index: at + again }));
  };
  const replaceAll = async () => {
    const count = findMatchesList.length;
    if (count === 0) return;
    if (await commitReplace(findMatchesList)) {
      session.notify(`${count} 件を置換しました（元に戻す 1 回で戻せます）`);
      setFind((f) => ({ ...f, index: -1 }));
    }
  };
  /** 一時停止（位置はコアが保つ。再開は少し戻して続ける）。 */
  const stopPlayback = () => {
    void session.run({ type: "SetPlaybackMode", mode: "paused" });
  };
  /** 再生・再開: 一時停止の位置（少し戻す）、無ければキャレットの発話の先頭から。 */
  const resumePlayback = async (segmentId: string | null) => {
    if (!hasAudio) return;
    const id = segmentId ?? segments[0]?.id ?? null;
    const before = session.playback;
    if (id && before?.segmentId !== id) {
      const moved = await session.run({ type: "SetLoopSegment", segmentId: id });
      if (moved.status === "rejected") return;
    }
    const cue = before?.mode === "paused" && before.segmentId === id ? before.cue : null;
    const back = getUiPrefs().assist.rewindSec * (session.document?.audio?.sampleRate ?? 16_000);
    if (cue !== null && back > 0) {
      await session.run({ type: "Seek", position: Math.max(0, Math.round(cue - back)) });
    }
    const result = await session.run({ type: "SetPlaybackMode", mode: "playing" });
    if (result.status === "rejected") session.notify(result.message);
  };
  const togglePlay = () => {
    if (session.playback?.mode === "playing") stopPlayback();
    else void resumePlayback(activeSegmentId);
  };
  /** 今の位置: 再生中はストリーム、止まっていれば頭出しの位置かキャレットの発話。 */
  const currentPosition = (edge: "start" | "end" = "start") => {
    const p = session.playback;
    if (p?.mode === "playing") return stream.get().playbackPosition;
    if (p?.cue !== null && p?.cue !== undefined) return p.cue;
    const segment = segments.find((s) => s.id === activeSegmentId);
    return segment ? segment[edge] : stream.get().playbackPosition;
  };
  const seekBy = (seconds: number) => {
    const total = session.document?.audio?.totalSamples ?? 0;
    const rate = session.document?.audio?.sampleRate ?? 16_000;
    const position = Math.max(0, Math.min(total, Math.round(currentPosition() + seconds * rate)));
    void session.run({ type: "Seek", position });
  };
  /** A・B を置く。もう一方と前後が逆になるなら、もう一方を消す。両方そろったら A-B ループにする。 */
  const setLoopPoint = async (point: "a" | "b") => {
    if (!hasAudio) return;
    const p = session.playback;
    const at = Math.round(currentPosition(point === "a" ? "start" : "end"));
    let a = p?.loopA ?? null;
    let b = p?.loopB ?? null;
    if (point === "a") {
      a = at;
      if (b !== null && b <= a) b = null;
    } else {
      b = at;
      if (a !== null && a >= b) a = null;
    }
    const result = await session.run({ type: "SetLoopPoints", a, b });
    if (result.status === "rejected") return session.notify(result.message);
    if (a !== null && b !== null) {
      await session.run({ type: "SetLoop", mode: "range" });
      session.notify("A-B ループにしました");
    }
  };
  const toggleSlowPlayback = () => {
    const slow = getUiPrefs().assist.slowRate;
    const current = session.playback?.rate ?? 1;
    const next = Math.abs(current - slow) < 0.01 ? 1 : slow;
    void session.run({ type: "SetRate", rate: next });
    session.notify(next === 1 ? "等速で再生します" : `${next} 倍速で再生します`);
  };
  // 打ち込むあいだは再生を止める（設定「編集と再生」）。
  const playingRef = useRef(playing);
  playingRef.current = playing;
  const stopPlaybackRef = useRef(stopPlayback);
  stopPlaybackRef.current = stopPlayback;
  useEffect(() => {
    const onBeforeInput = (event: Event) => {
      if (!playingRef.current || !getUiPrefs().assist.pauseWhileTyping) return;
      const target = event.target as Element | null;
      if (!target?.closest?.("[data-segment-text]")) return;
      stopPlaybackRef.current();
    };
    window.addEventListener("beforeinput", onBeforeInput, true);
    window.addEventListener("compositionstart", onBeforeInput, true);
    return () => {
      window.removeEventListener("beforeinput", onBeforeInput, true);
      window.removeEventListener("compositionstart", onBeforeInput, true);
    };
  }, []);

  const runShortcut = (action: ShortcutAction) => {
    switch (action) {
      case "save":
        onSave();
        return;
      case "undo":
        runHistory("undo");
        return;
      case "redo":
        runHistory("redo");
        return;
      case "home":
        onGoHome();
        return;
      case "togglePlayback":
        togglePlay();
        return;
      case "setLoopA":
      case "setLoopB":
        void setLoopPoint(action === "setLoopA" ? "a" : "b");
        return;
      case "slowPlayback":
        toggleSlowPlayback();
        return;
      case "toggleProofread":
        toggleProofread();
        return;
      case "nextUnproofed":
        goUnproofed(1);
        return;
      case "prevUnproofed":
        goUnproofed(-1);
        return;
      case "editNote": {
        const id = targetSegmentIds()[0] ?? activeSegmentId;
        if (id && !readOnly) {
          leaveText();
          setNoteFor(id);
        }
        return;
      }
      case "copyAll":
        copyAll();
        return;
      case "replaceInText":
        openFind(true);
        return;
      case "toggleTheme":
        toggleThemeMode();
        return;
      case "focusMode":
        updateUiPrefs({ focusMode: !getUiPrefs().focusMode });
        return;
      case "cyclePlaybackMode": {
        const next = nextLoopMode(session.playback?.loopMode ?? "off", hasLoopPoints(session.playback));
        void session.run({ type: "SetLoop", mode: next }).then((result) => {
          if (result.status === "rejected") session.notify(result.message);
        });
        return;
      }
      case "seekBack":
      case "seekForward":
        seekBy(action === "seekBack" ? -3 : 3);
        return;
      case "prevSegmentPlay":
      case "nextSegmentPlay": {
        const at = segments.findIndex((s) => s.id === activeSegmentId);
        const step = action === "prevSegmentPlay" ? -1 : 1;
        const next =
          at < 0 ? segments[0] : segments[Math.max(0, Math.min(segments.length - 1, at + step))];
        if (!next) return;
        jumpToSegment(next.id);
        setActiveSegmentId(next.id);
        void playFromSegment(next.id);
        return;
      }
      case "startRecognition":
        if (!hasAudio || asrRunning || saving || recording) return;
        if (engineUnavailable) {
          session.notify(engineUnavailableReason);
          return;
        }
        void session.run({ type: "StartRecognition" });
        return;
      case "renameSpeaker": {
        const id = targetSegmentIds()[0] ?? activeSegmentId;
        if (id) setNameEditRequest({ segmentId: id, nonce: Date.now() });
        return;
      }
      case "commandMenu":
        if (caretMenu) closeCaretMenu();
        else openCaretMenu();
        return;
      case "nextReview":
        goNextReview();
        return;
      case "prevReview":
        goPrevReview();
        return;
      case "focusBoundary":
        leaveText();
        timelineApi.current?.focusNearestBoundary();
        return;
      case "findInText":
        openFind();
        return;
      case "findNext":
        stepFind(1);
        return;
      case "findPrev":
        stepFind(-1);
        return;
      case "searchHistory":
        setFindList(true);
        openFind();
        return;
      case "openSettings":
        setSettingsOpen((v) => !v);
        return;
      case "shortcutList":
        setShowShortcuts((v) => !v);
        return;
    }
  };

  commandsRef.current = (event: KeyboardEvent) => {
    if (event.defaultPrevented) return;
    const typing = isTypingTarget(event.target);
    // Alt+0〜9: 話者の割り当て（話者メニューに出る番号）。
    const digit = speakerDigitFromEvent(event);
    if (digit !== null && !event.isComposing) {
      event.preventDefault();
      const speaker =
        digit === 0 ? null : (session.document?.speakers[digit - 1] ?? undefined);
      if (speaker === undefined) return;
      assignSpeaker(
        caretMenu?.segmentIds ?? targetSegmentIds(),
        speaker?.id ?? null,
      );
      if (caretMenu) closeCaretMenu();
      return;
    }
    const decision = decideEditKey({
      surface: "window",
      key: event.key,
      shiftKey: event.shiftKey,
      altKey: event.altKey,
      ctrlKey: event.ctrlKey,
      metaKey: event.metaKey,
      composing: event.isComposing,
      hasRange: false,
      inSegmentText: false,
      inField: false,
      typing,
      cleanSegment: isCleanSegmentTarget(event.target),
      redoable: isRedoableTarget(event.target),
      commandCombo: isCommandCombo(event),
      readOnly: false,
      shortcut: shortcutActionFromEvent(event, bindings),
      atStart: false,
      atEnd: false,
    });
    if (decision.type !== "shortcut") {
      if (isBrowserKey(event)) event.preventDefault();
      // 本文にいるときの Esc でも検索バーを閉じる（キャレットはそのまま）。
      else if (event.key === "Escape" && !event.isComposing && find.open && !caretMenu) {
        findOrigin.current = null;
        setFind((f) => ({ ...f, open: false }));
      }
      return;
    }
    event.preventDefault();
    runShortcut(decision.action);
  };

  const statusTrailing = (
    <>
      <button
        type="button"
        className={styles.review}
        disabled={reviewIds.length === 0}
        title="次の要確認箇所へ（提案・自動置換・未割当・ロック）"
        onClick={goNextReview}
      >
        要確認 {reviewIds.length}
      </button>
      {proofread.total > 0 && (
        <button
          type="button"
          className={styles.review}
          title={`校正済み ${proofread.done} / ${proofread.total}。押すと次の未校正の発話へ（Ctrl+Enter で校正済みにする）`}
          onClick={() => goUnproofed(1)}
        >
          校正 {proofPercent(proofread.done, proofread.total)}%
        </button>
      )}
      <span className={styles.position}>
        <PlaybackClock
          store={stream}
          sampleRate={session.document?.audio?.sampleRate ?? 16_000}
        />
      </span>
      <span>
        {editorStateLabel({
          saving,
          recording,
          locked: session.recognitionLocks.length > 0,
          editing: editingDraft,
          playing,
        })}
      </span>
    </>
  );

  return (
    <ShortcutBindingsContext.Provider value={bindings}>
      <div className={styles.shell}>
        <AppHeader
          projectName={projectName}
          projectTitle={session.project?.metadata?.title ?? null}
          onShowInfo={session.project ? () => setInfoOpen(true) : undefined}
          saveState={saveStateView}
          canUndo={session.canUndo || editingDraft}
          canRedo={session.canRedo}
          undoLabel={session.undoLabel}
          redoLabel={session.redoLabel}
          saving={saving}
          readOnly={readOnly}
          searchOpen={find.open}
          controls={headerActions}
          onSave={onSave}
          onSaveAs={onSaveAs}
          onExport={session.document ? () => setExportOpen(true) : undefined}
          onUndo={() => runHistory("undo")}
          onRedo={() => runHistory("redo")}
          onGoHome={onGoHome}
          onToggleSearch={() => (find.open ? closeFind(false) : openFind())}
          onCopyAll={session.document ? copyAll : undefined}
          settingsOpen={settingsOpen}
          onOpenSettings={() => setSettingsOpen((v) => !v)}
          onToggleShortcuts={() => setShowShortcuts((v) => !v)}
        />
        {session.project?.readOnly && (
          <ReadOnlyBanner
            reason={session.project.readOnly}
            onSaveAs={onSaveAs}
          />
        )}
        <RecoverySummary
          recoveries={recoveries}
          leftovers={leftovers}
          onGoHome={onGoHome}
        />
        <AsrJobsBar
          locks={session.recognitionLocks}
          candidates={session.asrRecoveryCandidates}
          rate={session.document?.audio?.sampleRate ?? 16_000}
          readOnly={readOnly}
          onCommand={session.run}
        />
        <div className={`${styles.editor} ${uiPrefs.focusMode ? styles.focus : ""}`}>
          {find.open && (
            <FindBar
              query={find.query}
              matches={findMatchesList}
              index={find.index}
              inputRef={findInputRef}
              onQuery={(query) => setFind({ open: true, query, index: -1 })}
              onStep={stepFind}
              onClose={closeFind}
              listOpen={findList}
              onToggleList={() => setFindList((v) => !v)}
              results={findResults}
              onPick={showMatch}
              replaceOpen={replace.open}
              onToggleReplace={() => {
                if (replace.open) setReplace((r) => ({ ...r, open: false }));
                else openFind(true);
              }}
              replacement={replace.text}
              onReplacement={(text) => setReplace((r) => ({ ...r, text }))}
              registerTerm={replace.register}
              onRegisterTerm={(register) => setReplace((r) => ({ ...r, register }))}
              onReplaceOne={() => void replaceOne()}
              onReplaceAll={() => void replaceAll()}
              replaceBlocked={replaceBlocked}
            />
          )}
          <PlayingHighlight store={stream} segments={segments} active={playing} />
          <Timeline
            document={session.document}
            playback={session.playback}
            store={stream}
            zoom={timelineZoom}
            onZoomChange={setTimelineZoom}
            activeSegmentId={activeSegmentId}
            selectedSegments={selectedSegments}
            onSeek={(position) =>
              void session.run({ type: "Seek", position: Math.round(position) })
            }
            onJumpToSegment={jumpToSegment}
            scrollRef={timelineScrollRef}
            apiRef={timelineApi}
            readOnly={saving || readOnly}
            recognitionLocks={session.recognitionLocks}
            onMoveBoundary={async (chunkId, to) => {
              const result = await session.run({
                type: "MoveChunkBoundary",
                chunkId,
                to: Math.round(to),
              });
              return result.status === "rejected"
                ? result.message || "境界を動かせません"
                : null;
            }}
            onMoveSegmentBoundary={async (segmentId, to) => {
              const doc = latestDocument.current ?? session.document;
              if (!doc) return "文書がありません";
              const result = await runOnText({
                type: "MoveSegmentBoundary",
                baseDocRevision: doc.docRevision,
                segmentId,
                to: Math.round(to),
              });
              return result.status === "rejected"
                ? result.message || "境界を動かせません"
                : null;
            }}
            onExitBoundary={() => {
              returnToText(activeSegmentId);
            }}
          />
          <LeaderLines
            document={session.document}
            zoom={timelineZoom}
            timelineRef={timelineScrollRef}
            activeSegmentId={activeSegmentId}
            selectedSegments={selectedSegments}
          />
            <Transcript
              document={session.document}
              partial={session.partial}
              partialRate={partialRate}
              lineHeight={lineHeight}
              onCommand={session.run}
              readOnly={saving || readOnly}
              focusSegmentId={focusSegmentId}
              followSegmentId={session.followSegmentId}
              onUserScrollTranscript={session.clearFollowSegment}
              onEditingChange={setEditingDraft}
              commitDraftsRef={commitDraftsRef}
              apiRef={textApi}
              selectedSegments={selectedSegments}
              onSelectedSegmentsChange={setSelectedSegments}
              onRenameParagraph={renameParagraph}
              nameEditRequest={nameEditRequest}
              showSpeakers={showSpeakers}
              onEditNote={readOnly ? undefined : (segmentId) => setNoteFor(segmentId)}
              banner={
                saveBanner && (
                  <SaveBannerView
                    banner={saveBanner}
                    onClose={() => setSaveBanner(null)}
                  />
                )
              }
              onActiveSegment={(segmentId) => {
                setActiveSegmentId(segmentId);
                // キャレットの発話はいつも知らせる（再生の始まり・発話ループの対象）。
                if (segmentId && session.playback?.segmentId !== segmentId) {
                  void session.run({
                    type: "SetLoopSegment",
                    segmentId,
                  });
                }
              }}
            />
        </div>
        {infoOpen && session.project && (
          <ProjectInfoDialog
            metadata={session.project.metadata ?? emptyMetadata()}
            facts={projectFacts(
              session.project,
              session.document?.audio,
              session.document?.segments.length ?? 0,
            )}
            readOnly={Boolean(session.project.readOnly)}
            onSave={(metadata) => session.run({ type: "SetProjectMetadata", metadata })}
            onClose={() => setInfoOpen(false)}
          />
        )}
        {exportOpen && (
          <ExportDialog
            segmentCount={session.document?.segments.length ?? 0}
            asksPath={Boolean(backend.writeFile && askExportPath)}
            audioAvailable={Boolean(session.document?.audio) && !recording}
            onCancel={() => setExportOpen(false)}
            onConfirm={(choice) => void runExport(choice)}
          />
        )}
        {showShortcuts && (
          <ShortcutBar
            bindings={bindings}
            overrides={session.keyBindings}
            onCommand={session.run}
            onClose={() => setShowShortcuts(false)}
          />
        )}
        <StreamStatusBar
          store={stream}
          status={session.status}
          lastResult={session.lastResult}
          recordingNote={recordingNote}
          onAction={runNoticeAction}
        >
          {statusTrailing}
        </StreamStatusBar>
        {caretMenu && session.document && (() => {
          const document = session.document;
          const ids = caretMenu.segmentIds;
          const targets = document.segments.filter((s) => ids.includes(s.id));
          const single = targets.length === 1 ? targets[0]! : null;
          const rate = document.audio?.sampleRate ?? 16_000;
          const names = new Map(document.speakers.map((s) => [s.id, s.name] as const));
          const current = currentSpeakerOf(ids);
          const currentName =
            current === "mixed"
              ? "複数の話者"
              : current === null
                ? "未割当"
                : (names.get(current) ?? "未割当");
          /** メニューを閉じて、本文に戻らずに別の画面へ進む。 */
          const leave = () => setCaretMenu(null);
          return (
            <CaretMenu
              x={caretMenu.x}
              y={caretMenu.y}
              label={
                targets.length === 0
                  ? "コマンド"
                  : `${targets.length > 1 ? `発話 ${targets.length} 件` : "この発話"} · ${currentName}`
              }
              onClose={closeCaretMenu}
            >
              <CommandMenu
                document={document}
                segmentIds={ids}
                currentSpeaker={current}
                readOnly={readOnly || saving}
                playing={session.playback?.mode === "playing"}
                showSpeakers={showSpeakers}
                voiceprintBlocker={
                  single
                    ? voiceprintEnrollBlocker(single, rate, hasAudio, readOnly || saving)
                    : "発話を 1 件だけ選んでください"
                }
                keys={{
                  playback: bindings.togglePlayback[0] ?? "",
                  rename: bindings.renameSpeaker[0] ?? "",
                  proofread: bindings.toggleProofread[0] ?? "",
                  note: bindings.editNote[0] ?? "",
                  copyAll: bindings.copyAll[0] ?? "",
                }}
                onToggleProofread={() => {
                  closeCaretMenu();
                  toggleProofread([...ids]);
                }}
                onEditNote={() => {
                  leave();
                  const id = ids[0] ?? activeSegmentId;
                  if (id) setNoteFor(id);
                }}
                onShowHistory={() => {
                  leave();
                  const id = ids[0] ?? activeSegmentId;
                  if (id) openHistory(id);
                }}
                onShowAllHistory={() => {
                  leave();
                  openHistory(null);
                }}
                onAssign={(speakerId) => {
                  assignSpeaker(ids, speakerId);
                  closeCaretMenu();
                }}
                onCreate={(name) => {
                  void createAndAssign(ids, name);
                  closeCaretMenu();
                }}
                onRename={() => {
                  leave();
                  const id = ids[0] ?? activeSegmentId;
                  if (id) setNameEditRequest({ segmentId: id, nonce: Date.now() });
                }}
                onManageSpeakers={() => {
                  leave();
                  setSpeakerManagerOpen(true);
                }}
                onToggleShowSpeakers={() => {
                  setShowSpeakers(!showSpeakers);
                  savePref(SHOW_SPEAKERS_KEY, showSpeakers ? "0" : "1");
                  closeCaretMenu();
                }}
                onTogglePlayback={() => {
                  closeCaretMenu();
                  if (session.playback?.mode === "playing") stopPlayback();
                  else void resumePlayback(ids[0] ?? activeSegmentId);
                }}
                onVoiceprint={() => {
                  if (!single) return;
                  const name = primarySpeakerLabel(single, names);
                  leave();
                  setPendingVoiceprint({
                    segmentId: single.id,
                    displayName: name === "未割当" ? "新規話者" : name,
                  });
                }}
                onMerge={() => {
                  leave();
                  setConfirmMerge([...ids]);
                }}
                onReRecognize={() => {
                  const first = targets[0];
                  const last = targets.at(-1);
                  closeCaretMenu();
                  if (!first || !last) return;
                  void session.run({ type: "ReRecognizeRange", from: first.start, to: last.end });
                }}
                onCopyWithSpeakers={(scope) => {
                  closeCaretMenu();
                  if (scope === "all") {
                    copyAll();
                    return;
                  }
                  let list = targets;
                  if (targets.length === 1) {
                    // キャレットだけなら、その段落。
                    list =
                      paragraphs.find((p) => p.segments.some((x) => x.id === targets[0]!.id))
                        ?.segments ?? targets;
                  }
                  const text = toSpeakerText(speakerBlocks(list, names), rate);
                  void navigator.clipboard?.writeText(text).then(
                    () => session.notify("話者つきでコピーしました"),
                    () => session.notify("クリップボードに書けませんでした", "error"),
                  );
                }}
                onExport={() => {
                  closeCaretMenu();
                  setExportOpen(true);
                }}
                onReRecognizeChunks={() => {
                  closeCaretMenu();
                  const chunkIds = [...new Set(targets.flatMap((t) => t.chunkIds))];
                  if (chunkIds.length === 0) return;
                  void session.run({ type: "RequestReRecognition", chunkIds });
                }}
                onCancelReRecognition={(() => {
                  const lock = session.recognitionLocks.find((l) =>
                    targets.some((t) => l.lockedSegmentIds.includes(t.id)),
                  );
                  if (!lock || lock.state === "cancelling") return undefined;
                  return () => {
                    closeCaretMenu();
                    void session.run({ type: "CancelJob", jobId: lock.jobId });
                  };
                })()}
                onApplySuggestion={(segmentId, suggestionId) => {
                  closeCaretMenu();
                  void runOnText({
                    type: "ApplySuggestion",
                    baseDocRevision: latestDocument.current?.docRevision ?? document.docRevision,
                    segmentId,
                    suggestionId,
                  });
                }}
                onDismissSuggestion={(segmentId, suggestionId) => {
                  void session.run({ type: "DismissSuggestion", segmentId, suggestionId });
                }}
              />
            </CaretMenu>
          );
        })()}
        {historyFor && (
          <ChangeHistoryDialog
            segmentId={historyFor.segmentId}
            history={session.changeHistory}
            excerpt={(() => {
              const seg = session.document?.segments.find((s) => s.id === historyFor.segmentId);
              return seg ? graphemeSlice(seg.text, 0, 40) : undefined;
            })()}
            onExportCsv={(records) => void exportHistoryCsv(records)}
            onJump={(segmentId) => {
              setHistoryFor(null);
              queueMicrotask(() => jumpToSegment(segmentId));
            }}
            onClose={() => {
              const id = historyFor.segmentId;
              setHistoryFor(null);
              if (id) queueMicrotask(() => jumpToSegment(id));
            }}
          />
        )}
        {noteFor && session.document && (() => {
          const segment = session.document.segments.find((s) => s.id === noteFor);
          if (!segment) return null;
          return (
            <NoteDialog
              excerpt={graphemeSlice(segment.text, 0, 40)}
              heading={segment.heading ?? ""}
              note={segment.note ?? ""}
              onSave={(heading, note) => saveNote(segment.id, heading, note)}
              onCancel={() => {
                setNoteFor(null);
                returnToText(segment.id);
              }}
            />
          );
        })()}
        {confirmMerge && (
          <ConfirmDialog
            title="選択した発話を結合します"
            body={
              `${confirmMerge.length} 件を 1 つの発話に結合します。\n` +
              "元に戻すで戻せます。再認識中の発話は結合できません。"
            }
            confirmLabel="結合する"
            onCancel={() => {
              setConfirmMerge(null);
              resumeText();
            }}
            onConfirm={() => {
              const ids = confirmMerge;
              setConfirmMerge(null);
              resumeText();
              void runOnText({
                type: "MergeSegments",
                baseDocRevision: latestDocument.current?.docRevision ?? 0,
                segmentIds: ids,
              });
            }}
          />
        )}
        {pendingVoiceprint && session.document && (() => {
          const segment = session.document.segments.find(
            (s) => s.id === pendingVoiceprint.segmentId,
          );
          if (!segment) return null;
          return (
            <VoiceprintDialog
              segment={segment}
              initialName={pendingVoiceprint.displayName}
              sampleRate={session.document.audio?.sampleRate ?? 16_000}
              onCancel={() => {
                setPendingVoiceprint(null);
                resumeText();
              }}
              onConfirm={(displayName) => {
                void session
                  .run({
                    type: "EnrollVoiceprint",
                    profileId: null,
                    displayName,
                    from: segment.start,
                    to: segment.end,
                  })
                  .then((result) => {
                    if (result.status === "rejected") return;
                    setPendingVoiceprint(null);
                    resumeText();
                  });
              }}
            />
          );
        })()}
        {pendingRename && (
          <ConfirmDialog
            title="話者を変更します"
            body={
              `話者分離で「${pendingRename.plan.from}」と判定したほかの発話（${pendingRename.plan.others} 件）も、` +
              `まとめて「${pendingRename.plan.to}」に変えますか？\n` +
              (pendingRename.plan.all.type === "merge"
                ? `すべてを選ぶと「${pendingRename.plan.from}」は「${pendingRename.plan.to}」に統合されます。`
                : `すべてを選ぶと話者「${pendingRename.plan.from}」の名前を「${pendingRename.plan.to}」に変えます。`) +
              "元に戻すで戻せます。"
            }
            cancelLabel="取消"
            secondaryLabel={`すべて（ほか ${pendingRename.plan.others} 件も）`}
            confirmLabel="この段落だけ"
            onCancel={() => {
              setPendingRename(null);
              backToText(pendingRename.segmentIds[0]);
            }}
            onSecondary={() => {
              applySpeakerChange(pendingRename.segmentIds, pendingRename.plan.all);
              setPendingRename(null);
              backToText(pendingRename.segmentIds[0]);
            }}
            onConfirm={() => {
              applySpeakerChange(pendingRename.segmentIds, pendingRename.plan.paragraph);
              setPendingRename(null);
              backToText(pendingRename.segmentIds[0]);
            }}
          />
        )}
        {speakerManagerOpen && session.document && (
          <SettingsPanel
            label="話者の管理"
            onClose={() => setSpeakerManagerOpen(false)}
          >
            <SpeakerManager
              document={session.document}
              readOnly={readOnly || saving}
              onCommand={session.run}
              onClose={() => setSpeakerManagerOpen(false)}
              selectedSegmentIds={[...selectedSegments]}
            />
          </SettingsPanel>
        )}
        {settingsOpen && (
          <SettingsPanel onClose={() => setSettingsOpen(false)}>
            <AsrSettingsPane
              projectName={session.project?.name ?? null}
              settings={session.asrSettings}
              features={session.features}
              voiceprints={session.voiceprints}
              status={session.status}
              partialRate={partialRate}
              onPartialRate={(rate) => {
                setPartialRate(rate);
                savePartialRate(rate);
              }}
              lineHeight={lineHeight}
              onLineHeight={(value) => {
                setLineHeight(value);
                saveLineHeight(value);
              }}
              showSpeakers={showSpeakers}
              onShowSpeakers={(value) => {
                setShowSpeakers(value);
                savePref(SHOW_SPEAKERS_KEY, value ? "1" : "0");
              }}
              timelineZoom={timelineZoom}
              onTimelineZoom={(value) => {
                setTimelineZoom(value);
                saveTimelineZoom(value);
              }}
              inputDevices={session.inputDevices}
              backend={backend}
              keyBindings={session.keyBindings}
              backups={session.backups}
              appDbBackups={session.appDbBackups}
              askPath={askPath}
              onCommand={session.run}
              onCollapse={() => setSettingsOpen(false)}
              onOpenLibrary={(tab) => {
                setSettingsOpen(false);
                onOpenLibraries(tab);
              }}
            />
          </SettingsPanel>
        )}
      </div>
    </ShortcutBindingsContext.Provider>
  );
}

/**
 * 再生中の発話を本文で示す（`data-playing`）。キャレットは動かさず、発話が画面の外へ出たら
 * 見える所まで寄せる（打ち込みの邪魔をしない）。描き直しを避けて DOM の印だけを付け替える。
 */
function PlayingHighlight({
  store,
  segments,
  active,
}: {
  store: StreamStore;
  segments: readonly { id: string; start: number; end: number }[];
  active: boolean;
}) {
  const position = useStreamValue(store, (v) => v.playbackPosition);
  const id = active ? segmentAt(segments, position) : null;
  useEffect(() => {
    if (!id) return;
    const els = window.document.querySelectorAll<HTMLElement>(
      `[data-segment="${CSS.escape(id)}"]`,
    );
    els.forEach((el) => el.setAttribute("data-playing", ""));
    // 本文を打ち込んでいるあいだは画面を動かさない（キャレットの所に留まる）。
    const typing = Boolean(
      (window.document.activeElement as HTMLElement | null)?.closest?.("[contenteditable='true']"),
    );
    els[0]?.scrollIntoView?.({ block: typing ? "nearest" : "center", behavior: "smooth" });
    return () => els.forEach((el) => el.removeAttribute("data-playing"));
  }, [id]);
  return null;
}

function PlaybackClock({
  store,
  sampleRate,
}: {
  store: StreamStore;
  sampleRate: number;
}) {
  const position = useStreamValue(store, (v) => v.playbackPosition);
  return <>{formatClock(position, sampleRate)}</>;
}

function StreamStatusBar({
  store,
  ...props
}: Omit<StatusBarProps, "inputLevel"> & { store: StreamStore }) {
  const inputLevel = useStreamValue(store, (v) => v.inputLevel);
  return <StatusBar {...props} inputLevel={inputLevel} />;
}


/** 保存中の編集の一時停止と保存範囲・保存の結果（pen.dev APP-06）。 */
function SaveBannerView({
  banner,
  onClose,
}: {
  banner: SaveBanner;
  onClose: () => void;
}) {
  if (banner.kind === "saving") {
    return (
      <div className={transcriptStyles.banner} role="status">
        <span className={transcriptStyles.bannerTitle}>
          {SAVE_BANNER_TEXT.savingLock}
        </span>
        <span>{SAVE_BANNER_TEXT.savingSnapshot}</span>
      </div>
    );
  }
  const failed = banner.kind === "failed";
  return (
    <div
      className={`${transcriptStyles.banner} ${
        failed ? transcriptStyles.bannerFailed : transcriptStyles.bannerSaved
      }`}
      role={failed ? "alert" : "status"}
    >
      <span className={transcriptStyles.bannerRow}>
        <span className={transcriptStyles.bannerTitle}>
          {failed
            ? `${SAVE_BANNER_TEXT.failedTitle}${banner.reason ? ` · ${banner.reason}` : ""}`
            : SAVE_BANNER_TEXT.savedTitle}
        </span>
        <span className={styles.bannerSpacer} />
        <Button onClick={onClose}>閉じる</Button>
      </span>
      <span>
        {failed ? SAVE_BANNER_TEXT.failedBody : SAVE_BANNER_TEXT.savedBody}
      </span>
    </div>
  );
}

/** 校正の進み具合（1 件でも済めば 1% 以上、全部済むまで 100% にしない）。 */
export function proofPercent(done: number, total: number): number {
  if (total <= 0 || done <= 0) return 0;
  if (done >= total) return 100;
  return Math.min(99, Math.max(1, Math.floor((done / total) * 100)));
}
