import { ExportDialog } from "../components/ExportDialog.tsx";
import type {
  Command,
  CommandResult,
  LeftoverView,
  RecordingState,
  RecoveryView,
  RecognitionLock,
} from "@desktop-asr/contract";
import { Sun } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import type { Backend } from "../backend/index.ts";
import { ActivityControls, hasActivity } from "../components/ActivityControls.tsx";
import { commandIcon } from "../components/menuCommandIcons.ts";
import type { MenuCommands } from "../components/menuCommands.ts";
import { ProjectName } from "../components/ProjectName.tsx";
import { QuickMenu, keyOf, type HeaderSaveState } from "../components/QuickMenu.tsx";
import { activeSource } from "../components/RecordingSourcePicker.tsx";
import { NoteDialog } from "../components/NoteDialog.tsx";
import { ChangeHistoryDialog } from "../components/ChangeHistoryDialog.tsx";
import { BODY_SIZE_MAX, BODY_SIZE_MIN, getUiPrefs, updateUiPrefs, useUiPrefs } from "./uiPrefs.ts";
import { AsrSettingsPane, openDisplaySection } from "../components/AsrSettingsPane.tsx";
import { ShortcutBar } from "../components/ShortcutBar.tsx";
import type { SettingsPathKind } from "./pathKinds.ts";
import { nextRecordingNote } from "./recordingStatus.ts";
import { loadLineHeight, saveLineHeight } from "./lineHeight.ts";
import { loadPartialRate, savePartialRate } from "./typewriter.ts";
import { loadPref, savePref } from "./localPref.ts";
import { saveTimelineZoom } from "./timelineView.ts";
import { SHOW_SPEAKERS_KEY, useDisplayImported } from "./displayPrefs.ts";
import { SettingsPanel } from "../components/SettingsPanel.tsx";
import { ReadOnlyBanner } from "../components/ReadOnlyBanner.tsx";
import { RecoverySummary } from "../components/RecoverySummary.tsx";
import { AsrJobsBar } from "../components/AsrJobsBar.tsx";
import { LeaderLines, type LeaderLinesApi } from "../components/LeaderLines.tsx";
import { Timeline, type TimelineApi } from "../components/Timeline.tsx";
import type { TimelineSelection } from "../components/TimelineEdit.tsx";
import { StopRecordingDialog } from "../components/StopRecordingDialog.tsx";
import { TrimBar } from "../components/TrimBar.tsx";
import { FindBar } from "../components/FindBar.tsx";
import type { BodyEditAction } from "../components/CommandMenu.tsx";
import { EditorCommandMenu } from "../components/EditorCommandMenu.tsx";
import { EmptyTranscript } from "../components/EmptyTranscript.tsx";
import { PlayerBar } from "../components/PlayerBar.tsx";
import { SideMenu } from "../components/SideMenu.tsx";
import { useSidePanel } from "./useSidePanel.ts";
import { VoiceprintDialog } from "../components/VoiceprintDialog.tsx";
import { buildParagraphs } from "./paragraphs.ts";
import { ConfirmDialog } from "../components/ConfirmDialog.tsx";
import { resolvedScheme, toggleThemeMode } from "./appearance.ts";
import { Transcript, type TranscriptApi } from "../components/Transcript.tsx";
import type { HistoryDirection, SelectionRecognition } from "./bodyEditing.ts";
import { loadTimelineZoom } from "./timelineView.ts";
import type { BodySelection } from "./documentSelection.ts";
import { graphemeSlice } from "./textOffsets.ts";
import type { NoticeAction } from "./noticeGuide.ts";
import { ShortcutBindingsContext } from "./shortcutHints.tsx";
import styles from "./MainEditor.module.css";
import { decideEditKey, keyInput } from "./editKeyPolicy.ts";
import {
  resolveBindings,
  isBrowserKey,
  isCleanSegmentTarget,
  isRedoableTarget,
  isCommandCombo,
  isTypingTarget,
  REPEATABLE,
  comboFromEvent,
  shortcutActionFromEvent,
  speakerNumber,
  shortcutActionOf,
  type AppAction,
  type ShortcutAction,
} from "./keyboardShortcuts.ts";
import type { EditMode } from "./timelineEdit.ts";
import { hasLoopPoints } from "./playbackMode.ts";
import { carriedSegment, useReplacements } from "./carriedCaret.ts";
import { useSelectionLoop } from "./useSelectionLoop.ts";
import { metadataRows, recordedClock } from "./projectMetadata.ts";
import { nearestSuggestion, segmentCommands } from "./segmentCommands.ts";
import { primarySpeakerLabel } from "./speakerText.ts";
import type { DocumentSession } from "./useDocumentSession.ts";
import { voiceprintEnrollBlocker } from "./voiceprintEligibility.ts";
import type { VoiceprintRequest } from "./voiceprintSource.ts";
import { exportCommands, type AskExportPath } from "./exportCommands.ts";
import { editorStateLabel } from "./editorState.ts";
import { EditorStatusItems, PlayingHighlight, StreamStatusBar } from "./EditorStatus.tsx";
import { SaveBannerView, useSaveBanner } from "./SaveBanner.tsx";
import { useFindReplace } from "./useFindReplace.ts";
import { openModal } from "./useModalFocus.ts";
import { useSpaceKey } from "./useSpaceKey.ts";
import { usePlaybackCommands } from "./usePlaybackCommands.ts";
import { useProofreading } from "./useProofreading.ts";
import { useSpeakerCommands } from "./useSpeakerCommands.ts";
import { trimCommands } from "./trimCommands.ts";
import { useCaretTime } from "./caretTime.ts";
import { useStreamStore } from "./useStreamVisuals.ts";
import { useChunkEdgeKeys } from "./useChunkEdgeKeys.ts";
import { tr } from "../i18n.ts";

export interface MainEditorProps {
  /** 確認が必要な知らせの件数（ステータスバーに出す）。 */
  noticeBadge?: ReactNode;
  backend: Backend;
  /** 設定の書き出し・取り込みの保存先を選ぶ。 */
  askPath?: (kind: SettingsPathKind) => Promise<string | null>;
  /** 書き出し先を選ぶ（書き込める Backend のとき）。 */
  askExportPath?: AskExportPath;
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
  /** 増えるたびに文書情報を出す（空のプロジェクトを作った）。 */
  projectInfoRequest?: number;
  /** 録音を始める（内容のある文書なら、保存の確認をしてから新しい文書で始める）。 */
  onStartRecording?: () => void;
  /** 録音を予約する（使えないときは渡さない）。 */
  onReserve?: () => void;
  /** 予約している録音の表示。 */
  reservationChip?: ReactNode;
  /** 動画・音声ファイルを選び、新しい文書を作る確認へ進む。 */
  onImportMedia: () => void;
  /** 本文の未確定の入力をすべて確定する関数の置き場（保存・終了・画面の移動の前に使う）。 */
  commitDraftsRef: RefObject<(() => Promise<boolean>) | null>;
  /** どの画面でも効く操作（開く・新規作成・ほかの画面への移動など）。 */
  onAppCommand?: (action: AppAction) => void;
  /** 切り取った音声があれば、確認して保存する（音声の全体を使う操作の前）。やめたら false。 */
  settleTrim?: () => Promise<boolean>;
}

/** 段落の分かれ目だけが要る所で使う（話者名は見ない）。 */
const PENDING_EDIT: CommandResult = {
  status: "rejected",
  code: "PendingEdit",
  message: tr("mainEditor.pendingEditMessage"),
};
const TRIM_KEPT: CommandResult = {
  status: "rejected",
  code: "UnsavedChanges",
  message: tr("mainEditor.unsavedChangesMessage"),
};
/** 録音するもの（カードの説明）。 */
const SOURCE_TEXT = {
  meeting: tr("mainEditor.sourceTextMeeting"),
  mic: tr("mainEditor.sourceTextMic"),
  loopback: tr("mainEditor.sourceTextLoopback"),
} as const;
const NO_NAMES: ReadonlyMap<string, string> = new Map();

const NO_LOCKS: RecognitionLock[] = [];

/**
 * APP-01〜07 Main Editor（v5.1: クイックメニュー（タイトルバーを兼ねる）・縦タイムライン・引出線・段落の本文・再生ツールバー・サイドメニュー・ステータスバー）。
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
  projectInfoRequest = 0,
  onStartRecording,
  onImportMedia,
  onReserve,
  reservationChip = null,
  commitDraftsRef,
  noticeBadge,
  onAppCommand,
  settleTrim = () => Promise.resolve(true),
}: MainEditorProps) {
  // 再生位置・入力レベルは使う部品だけが購読する（毎フレームの全体再描画を避ける）。
  const stream = useStreamStore(backend);
  const caretTime = useCaretTime(backend, session.document);
  // 認識設定と情報は設定のパネルにまとめる。
  const [settingsOpen, setSettingsOpen] = useState(false);
  /** 次に開く設定を、詳細設定から始める（知らせ・メニューの並びから開いたとき）。 */
  const [settingsDetail, setSettingsDetail] = useState(false);
  // 知らせの「認識設定を開く」（C1）: 設定のパネルを開く。
  useEffect(() => {
    if (!asrSettingsRequest) return;
    setSettingsDetail(true);
    setSettingsOpen(true);
  }, [asrSettingsRequest]);
  const runNoticeAction = (action: NoticeAction) => {
    if (action === "saveAs") onSaveAs();
    else if (action === "openAsrSettings") {
      setSettingsDetail(true);
      setSettingsOpen(true);
    }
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
  /** 編集する対象（本文の文字か、タイムラインの区間）。 */
  const [editMode, setEditMode] = useState<EditMode>("segment");
  const editModeRef = useRef(editMode);
  const changeEditMode = (next: EditMode) => {
    if (editModeRef.current === next) return;
    if (next === "timeline") leaveText();
    else setSelectedSegments(new Set());
    editModeRef.current = next;
    setEditMode(next);
  };
  const changeMode = useRef(changeEditMode);
  changeMode.current = changeEditMode;
  // 本文を押した・本文へ移る操作をしたら、セグメント編集に戻す。
  useEffect(() => {
    const onFocus = (event: FocusEvent) => {
      if ((event.target as Element).closest?.("[data-transcript-body]")) changeMode.current("segment");
    };
    window.document.addEventListener("focusin", onFocus);
    return () => window.document.removeEventListener("focusin", onFocus);
  }, []);
  /** キャレット位置のコマンドメニュー（Ctrl+Space）。 */
  const [caretMenu, setCaretMenu] = useState<{
    x: number;
    y: number;
    segmentIds: string[];
    /** 文字を選んで開いた。 */
    ranged: boolean;
  } | null>(null);
  /** メニューを開く前の本文の選択（閉じたら戻す）。 */
  const savedRange = useRef<BodySelection | null>(null);
  /** メニューから開く確認（結合・声紋登録）。メニューを閉じても残す。 */
  const [renameRequest, setRenameRequest] = useState(0);
  const [confirmStop, setConfirmStop] = useState(false);
  const [confirmMerge, setConfirmMerge] = useState<string[] | null>(null);
  const [pendingVoiceprint, setPendingVoiceprint] = useState<VoiceprintRequest | null>(null);
  /** 名前欄を開く依頼（F2）。 */
  const [nameEditRequest, setNameEditRequest] = useState<{
    segmentId: string;
    nonce: number;
  } | null>(null);
  /** 見出し・メモを編集している発話。 */
  const [noteFor, setNoteFor] = useState<string | null>(null);
  const panel = useSidePanel();
  const { showBeside, release } = panel;
  const showInfo = useRef(showBeside);
  showInfo.current = showBeside;
  useEffect(() => {
    if (projectInfoRequest) showInfo.current("projectInfo");
  }, [projectInfoRequest]);
  // 録音・読み込みが始まって空でなくなったら、横に並べた文書情報をしまう。
  const releaseInfo = useRef(release);
  releaseInfo.current = release;
  const blank = !session.document?.audio && (session.document?.segments.length ?? 0) === 0;
  useEffect(() => {
    if (!blank) releaseInfo.current();
  }, [blank]);
  /** 文書情報を開き、録音開始時刻の欄へ移る。 */
  const askStartTime = () => {
    panel.show("projectInfo");
    window.setTimeout(() =>
      window.document.querySelector<HTMLInputElement>("[data-recorded-at]")?.focus(),
    );
  };
  /** 発話の変更履歴のダイアログ（全体はサイドメニュー）。 */
  const [historyFor, setHistoryFor] = useState<{ segmentId: string } | null>(null);
  const openHistory = (segmentId: string | null) => {
    if (segmentId === null) return panel.show("history");
    leaveText();
    setHistoryFor({ segmentId });
    void session.run({ type: "GetChangeHistory", segmentId });
  };
  const uiPrefs = useUiPrefs();
  const nameInQuickMenu = Object.values(uiPrefs.quick).some((ids) => ids.includes("documentName"));
  // 開いたプロジェクトに中断された認識が残っていないか、コアに確かめる（復旧候補の一覧が届く）。
  const projectKey = session.project?.path ?? (session.document ? "unsaved" : null);
  useEffect(() => {
    if (!projectKey) return;
    void session.run({ type: "RefreshAsrRecoveryCandidates" });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [projectKey]);
  const timelineScrollRef = useRef<HTMLDivElement>(null);
  const leaderApi = useRef<LeaderLinesApi>(null);
  /** 本文のその発話へ移る（同じ発話へ続けて移るときも scrollIntoView させる）。 */
  const jumpToSegment = (segmentId: string) => {
    setFocusSegmentId(null);
    queueMicrotask(() => setFocusSegmentId(segmentId));
  };
  /** 本文のその発話へ移り、操作の対象にする。 */
  const goTo = (segmentId: string) => {
    jumpToSegment(segmentId);
    setActiveSegmentId(segmentId);
  };
  const [focusSegmentId, setFocusSegmentId] = useState<string | null>(null);
  const [activeSegmentId, setActiveSegmentId] = useState<string | null>(null);
  // 発話が差し替わったら（再認識・結合・分割）、操作の対象も同じ所の発話にする。
  const replacements = useReplacements(session.document?.segments);
  useEffect(() => {
    const now = session.document?.segments;
    if (!now || activeSegmentId === null || now.some((s) => s.id === activeSegmentId)) return;
    setActiveSegmentId(carriedSegment(replacements.current, activeSegmentId, now));
  }, [session.document?.segments, activeSegmentId, replacements]);
  const [showShortcuts, setShowShortcuts] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const [partialRate, setPartialRate] = useState(loadPartialRate);
  const [lineHeight, setLineHeight] = useState(loadLineHeight);
  useDisplayImported(() => {
    setShowSpeakers(loadPref(SHOW_SPEAKERS_KEY) !== "0");
    setTimelineZoom(loadTimelineZoom());
    setPartialRate(loadPartialRate());
    setLineHeight(loadLineHeight());
  });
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
  const runHistory = (direction: HistoryDirection) => {
    // タイムライン編集では、本文へカーソルを移さない。
    if (editModeRef.current === "timeline") {
      // 頼んだばかりの文字起こしがあれば、先にそれを取り消す。
      const back = direction === "undo" ? timelineApi.current?.takeBack() : null;
      if (back === "running") {
        const jobId = session.recognitionLocks.at(-1)?.jobId;
        if (jobId) void session.run({ type: "CancelJob", jobId });
      }
      if (back) return;
      void session.run({ type: direction === "undo" ? "Undo" : "Redo" });
    } else textApi.current?.history(direction);
  };
  /** 打っている途中の文字を文書へ入れる。断られたら false。 */
  const commitDrafts = async () => (await commitDraftsRef.current?.()) ?? true;
  /** 発話を対象にする操作。打っている途中の文字を先に文書へ入れ、最新の版に対して送る。 */
  const runOnText = async (
    command: Extract<Command, { baseDocRevision: number }>,
    /** 入力を文書に入れ終え、送る直前。 */
    onSend?: () => void,
  ): Promise<CommandResult> => {
    if (!(await commitDrafts())) return PENDING_EDIT;
    const baseDocRevision = latestDocument.current?.docRevision ?? command.baseDocRevision;
    onSend?.();
    return session.run({ ...command, baseDocRevision });
  };
  /**
   * 発話を編集できなくする・差し替える操作（認識・再認識・復旧）。打っている途中の文字を先に文書へ入れる
   * （始まった後では入れられず、結果で発話が替わると失われる）。
   */
  const runAfterDrafts = async (command: Command): Promise<CommandResult> => {
    const replaces =
      command.type === "StartRecognition" ||
      command.type === "ReRecognizeRange" ||
      command.type === "RequestReRecognition" ||
      command.type === "RecoverAsrJournal";
    if (replaces && !(await commitDrafts())) return PENDING_EDIT;
    if (command.type === "StartRecognition" && !(await settleTrim())) return TRIM_KEPT;
    return session.run(command);
  };
  // 一時停止中も録音の扱い（取り込み・認識はできない）。
  const paused = recordingState === "paused";
  // マイクを失って開き直している間は再開できない（開けたら音で自動再開）。
  const waitingDevice =
    session.status?.recording.autoResume === "waitingForDevice";
  const recording = recordingState === "recording" || paused;
  // 確認している間に録音が終わったら閉じる（次の録音で出したままにしない）。
  useEffect(() => {
    if (!recording) setConfirmStop(false);
  }, [recording]);
  const hasContent = (session.document?.segments.length ?? 0) > 0;
  const saving = session.status?.save.state === "saving";
  // 停止・取り消しの途中も、終わるまでは次の認識・録音を始められない。
  const asrRunning =
    session.status?.asr.state === "running" ||
    session.status?.asr.state === "cancelling";
  const engineUnavailable = session.status?.engines.live === "error";
  const engineUnavailableReason =
    session.status?.issues.find((i) => i.code === "asrUnavailable")?.message ??
    tr("mainEditor.engineUnavailableReason");
  const readOnly = Boolean(session.project?.readOnly);
  const startClock = recordedClock(session.project?.metadata?.recordedAt);
  /** タイムラインの目盛りを、録音時間と録音時刻とで切り替える。 */
  const toggleTimelineClock = () => {
    const next = !getUiPrefs().timelineClock;
    updateUiPrefs({ timelineClock: next });
    if (!next || startClock !== null || !session.document) return;
    if (readOnly) {
      session.notify(tr("mainEditor.toggleTimelineClockNotify"));
      return;
    }
    session.notify(tr("mainEditor.toggleTimelineClockNotify2"), "warning");
    askStartTime();
  };
  const projectName = session.project?.name ?? tr("common.untitled");
  const hasAudio = Boolean(session.document?.audio);

  // ウィンドウのショートカット（v3.0 §5）。処理は描画ごとに最新へ差し替える（commandsRef）。
  const commandsRef = useRef<(event: KeyboardEvent) => void>(() => {});
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => commandsRef.current(event);
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const recognitionDisabledReason = readOnly
    ? (session.project?.readOnly ?? tr("common.isReadOnly"))
    : engineUnavailable
      ? engineUnavailableReason
      : asrRunning
        ? tr("mainEditor.recognitionDisabledReason")
        : recording
          ? tr("mainEditor.recognitionDisabledReason2")
          : saving
            ? tr("mainEditor.recognitionDisabledReason3")
            : !hasAudio
              ? tr("mainEditor.recognitionDisabledReason4")
              : undefined;

  // 再生バーの中に出す、録音・文字起こしの操作。
  const activity = {
    recording,
    asr: session.status?.asr,
    start:
      recognitionDisabledReason !== undefined
        ? null
        : session.status?.asr.resumable
          ? ("resume" as const)
          : hasContent
            ? null
            : ("new" as const),
  };

  const saveStateView: HeaderSaveState =
    session.status?.save.state === "saving"
      ? "saving"
      : session.status?.save.state === "failed"
        ? "failed"
        : session.status?.save.state === "dirty" || editingDraft
          ? "dirty"
          : "saved";
  const segments = session.document?.segments ?? [];
  // ---- ショートカットの対象と操作（段階 7）----
  /** 対象の発話: タイムライン編集で選んだチャンク → 本文の範囲選択 → 段落名で選んだ発話 → キャレットの発話。 */
  const targetSegmentIds = (): string[] => {
    const inTimeline = timelineApi.current?.selection();
    if (inTimeline) return inTimeline.segmentIds;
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
  const locked = readOnly || saving;
  const {
    assignSpeaker,
    createAndAssign,
    applySpeakerChange,
    renameParagraph,
    pendingRename,
    closeRename,
  } = useSpeakerCommands({ latestDocument, locked, run: session.run, runOnText });
  const spaceHeld = useRef(false);
  const loopSelection = useSelectionLoop({
    backend,
    document: session.document,
    enabled: Boolean(session.document?.audio) && !recording,
    playback: session.playback,
    run: session.run,
  });
  const playback = usePlaybackCommands({
    session,
    loopSelection: async () => {
      const span = timelineApi.current?.selection();
      return span?.ranged
        ? loopSelection.place({ a: Math.round(span.start), b: Math.round(span.end) })
        : loopSelection.settle();
    },
    timelineStart: () => {
      const span = timelineApi.current?.selection();
      return span?.ranged ? span.start : (timelineApi.current?.cursor() ?? null);
    },
    timelineRanged: () => timelineApi.current?.selection()?.ranged ?? false,
    stream,
    segments,
    activeSegmentId,
    caretPosition: () => textApi.current?.caretPosition() ?? Promise.resolve(null),
    spaceHeld,
  });
  const { playing } = playback;
  const proofreading = useProofreading({
    segments,
    activeSegmentId,
    latestDocument,
    locked,
    goTo,
    runOnText,
    notify: session.notify,
  });
  const paragraphs = useMemo(() => buildParagraphs(segments, NO_NAMES), [segments]);
  const find = useFindReplace({
    session,
    segments,
    paragraphs,
    latestDocument,
    activeSegmentId,
    textApi,
    onShow: (segmentId) => leaderApi.current?.center(segmentId),
    replaceBlocked: readOnly ? tr("common.isReadOnly") : saving ? tr("mainEditor.recognitionDisabledReason3") : null,
  });
  const exporting = exportCommands({
    backend,
    session,
    askExportPath,
    latestDocument,
    commitDrafts,
  });
  const trimBlocked = readOnly
    ? tr("common.isReadOnly")
    : recording
      ? tr("mainEditor.trimBlocked")
      : asrRunning
        ? tr("mainEditor.trimBlocked2")
        : saving
          ? tr("mainEditor.recognitionDisabledReason3")
          : hasAudio
            ? null
            : tr("common.noAudio");
  const { trimTo, runTrim } = trimCommands({
    backend,
    session,
    blocked: trimBlocked,
    latestDocument,
    textApi,
    commitDrafts,
  });
  /** 書き出しの画面を開く。切り取った音声があれば、先に保存する。 */
  const openExport = () => {
    void commitDrafts().then(async (ok) => {
      if (ok && (await settleTrim())) setExportOpen(true);
    });
  };
  const saveBanner = useSaveBanner(session.status);
  /** 本文を離れて開く操作（見出し・メモ、境界の調整）の前の選択。閉じたら戻す。 */
  const leftAt = useRef<BodySelection | null>(null);
  const leaveText = () => {
    leftAt.current = textApi.current?.selection() ?? textApi.current?.lastSelection() ?? null;
  };
  const returnToText = (segmentId: string | null) => {
    if (editModeRef.current === "timeline") {
      window.setTimeout(() => timelineApi.current?.focusCursor());
      return;
    }
    const selection = leftAt.current ?? textApi.current?.lastSelection();
    leftAt.current = null;
    if (selection) {
      // ほかの発話を直していたら、キャレットだけを戻し、見ている所は動かさない。
      const reveal = !segmentId || selection.focus.segmentId === segmentId;
      queueMicrotask(() => textApi.current?.select(selection, reveal));
    } else if (segmentId) queueMicrotask(() => jumpToSegment(segmentId));
  };
  const openCaretMenu = (at?: { x: number; y: number }) => {
    const selection = window.getSelection();
    const range =
      selection && selection.rangeCount > 0 ? selection.getRangeAt(0) : null;
    savedRange.current = textApi.current?.selection() ?? null;
    const cursor = window.document.querySelector("[data-timeline-cursor]");
    let rect = (at ? null : cursor)?.getBoundingClientRect() ?? range?.getBoundingClientRect();
    if (!rect || (rect.width === 0 && rect.height === 0)) {
      const host = activeSegmentId
        ? window.document.getElementById(`segment-${activeSegmentId}`)
        : null;
      rect = host?.getBoundingClientRect() ?? new DOMRect(240, 120, 0, 0);
    }
    const ids = targetSegmentIds();
    // 右クリックは、押した所の発話を対象にする（話者名で選んだ発話の上なら、その選択のまま）。
    const pressed = at && selection?.isCollapsed ? savedRange.current?.focus.segmentId : undefined;
    setCaretMenu({
      x: at?.x ?? rect.left,
      y: at?.y ?? rect.bottom,
      segmentIds: pressed && !ids.includes(pressed) ? [pressed] : ids,
      ranged: savedRange.current !== null && selection?.isCollapsed === false,
    });
  };

  /** メニューから開いた確認を閉じたあと、本文の選択に戻す。表示位置は動かさない。 */
  const resumeText = () => {
    const range = savedRange.current;
    savedRange.current = null;
    if (editModeRef.current === "timeline") {
      window.setTimeout(() => timelineApi.current?.focusCursor());
      return;
    }
    queueMicrotask(() => {
      if (range) textApi.current?.select(range, false);
    });
  };

  /** メニューを閉じて本文の選択に戻す。 */
  const closeCaretMenu = () => {
    setCaretMenu(null);
    resumeText();
  };

  /** コマンドメニュー・クイックメニューの編集: メニューを閉じ、元の選択・キャレットに戻してから行う。 */
  const editFromMenu = (action: BodyEditAction) => {
    // 読むのは押した直後（利用者の操作の中）でないと断られる。
    const text = action === "paste" ? navigator.clipboard?.readText() : undefined;
    closeCaretMenu();
    if (action === "paste") {
      Promise.resolve(text).then(
        (value) => {
          if (value) textApi.current?.paste(value);
        },
        () => session.notify(tr("mainEditor.editFromMenuNotify"), "warning"),
      );
      return;
    }
    queueMicrotask(() => {
      if (action === "selectAll") textApi.current?.selectAll();
      else if (action === "break") textApi.current?.breakParagraph();
      else if (action === "split") textApi.current?.splitSpeaker();
      else window.document.execCommand(action);
    });
  };

  // ---- タイムライン編集で選んだ区間への操作 ----
  const onTimelineText = (command: Extract<Command, { baseDocRevision: number }>) => {
    if (locked) return session.notify(tr("common.cannotEditNow"));
    void runOnText(command);
  };
  /** 範囲を 1 つのチャンクに切り出して認識する。始められなければ理由を返す。 */
  const recut = async ({ start, end }: { start: number; end: number }): Promise<string | null> => {
    if (locked) return tr("common.cannotEditNow");
    const result = await runOnText({
      type: "RecutChunk",
      baseDocRevision: 0,
      from: Math.round(start),
      to: Math.round(end),
    });
    return result.status === "rejected" ? result.message : null;
  };
  const recognizeChunks = (selection: TimelineSelection) => {
    if (selection.segmentIds.length === 0 && !selection.ranged) return timelineApi.current?.openNewChunk();
    timelineApi.current?.recognize(selection);
  };
  /** 鳴らしている間に別の区間を選んだら、少し待ってそこへ移る。 */
  const following = useRef(0);
  useEffect(() => () => window.clearTimeout(following.current), []);
  const onSelectUnit = (selection: TimelineSelection) => {
    setSelectedSegments(new Set(selection.segmentIds));
    const first = selection.segmentIds[0];
    if (first) {
      setActiveSegmentId(first);
      window.document.getElementById(`segment-${first}`)?.scrollIntoView({ block: "nearest" });
    }
    window.clearTimeout(following.current);
    if (!playing || !selection.ranged || session.playback?.loopMode !== "range") return;
    following.current = window.setTimeout(
      () => void loopSelection.place({ a: Math.round(selection.start), b: Math.round(selection.end) }),
      250,
    );
  };
  /** 鳴らしている位置（止めていれば、その位置）で分ける。 */
  const splitAtPlayback = () => {
    const at = playing
      ? stream.get().playbackPosition
      : (timelineApi.current?.cursor() ?? session.playback?.cue);
    if (at === null || at === undefined) return session.notify(tr("mainEditor.splitAtPlaybackNotify"));
    onTimelineText({ type: "SplitAt", baseDocRevision: 0, at: Math.round(at) });
  };

  const reRecognizeSelection = (mode: SelectionRecognition) => {
    const inTimeline = timelineApi.current?.selection();
    if (inTimeline) return recognizeChunks(inTimeline);
    if (!textApi.current?.reRecognizeSelection(mode)) {
      session.notify(tr("mainEditor.reRecognizeSelectionNotify"));
    }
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
  /** 対象の発話。メニューを開いていれば、そのメニューの対象。 */
  const shortcutTargets = () => caretMenu?.segmentIds ?? targetSegmentIds();
  /** 発話への操作。できない理由があれば知らせる。 */
  const onSegments = (
    run: (commands: ReturnType<typeof segmentCommands>) => string | null | undefined | void,
  ) => {
    const doc = session.document;
    if (!doc) return;
    // 確認を閉じたら、いまの選択に戻す。
    if (!caretMenu) savedRange.current = textApi.current?.selection() ?? null;
    const segmentIds = shortcutTargets();
    if (caretMenu) setCaretMenu(null);
    const reason = run(
      segmentCommands({
        document: doc,
        segmentIds,
        readOnly: locked,
        session: { run: runAfterDrafts, recognitionLocks: session.recognitionLocks },
        paragraphs,
        exporting,
      }),
    );
    if (reason) session.notify(reason);
  };
  /** カーソルに近い提案を適用・却下する。 */
  const resolveSuggestion = (apply: boolean) => {
    const at = textApi.current?.selection()?.focus;
    const segment = session.document?.segments.find((s) => s.id === (at?.segmentId ?? activeSegmentId));
    const suggestion = segment && nearestSuggestion(segment, at?.codeUnit ?? 0);
    if (!segment || !suggestion) return session.notify(tr("mainEditor.resolveSuggestionNotify"));
    if (locked || segment.locked) return session.notify(tr("common.cannotEditNow"));
    const target = { segmentId: segment.id, suggestionId: suggestion.id };
    if (apply) void runOnText({ type: "ApplySuggestion", baseDocRevision: 0, ...target });
    else void session.run({ type: "DismissSuggestion", ...target });
  };
  const toggleSpeakerNames = () => {
    setShowSpeakers(!showSpeakers);
    savePref(SHOW_SPEAKERS_KEY, showSpeakers ? "0" : "1");
  };
  const startRecording =
    onStartRecording ?? (() => void session.run({ type: "StartRecording" }));
  const edgeMoved = useChunkEdgeKeys({
    commit: () => timelineApi.current?.commitChunkEdge(),
    cancel: () => timelineApi.current?.cancelChunkEdge(),
  });
  const runShortcut = (action: ShortcutAction, repeat = false) => {
    switch (action) {
      case "unassignSpeaker":
      case "assignSpeaker1":
      case "assignSpeaker2":
      case "assignSpeaker3":
      case "assignSpeaker4":
      case "assignSpeaker5":
      case "assignSpeaker6":
      case "assignSpeaker7":
      case "assignSpeaker8":
      case "assignSpeaker9": {
        const no = speakerNumber(action);
        const speaker = no === 0 ? null : session.document?.speakers[no - 1];
        if (speaker === undefined) return;
        assignSpeaker(shortcutTargets(), speaker?.id ?? null);
        if (caretMenu) closeCaretMenu();
        return;
      }
      case "toggleEditMode":
        if (!hasAudio) session.notify(tr("timelineEdit.nothing"));
        else if (editMode === "timeline") timelineApi.current?.exit();
        else timelineApi.current?.enter();
        return;
      case "splitAtPlayback":
        splitAtPlayback();
        return;
      // 本文と、タイムラインがそれぞれ受ける。
      case "breakParagraph":
      case "splitSpeaker":
      case "mergeSelection":
      case "timelinePrev":
      case "timelineNext":
      case "timelinePrevFine":
      case "timelineNextFine":
      case "timelinePrevSegment":
      case "timelineNextSegment":
      case "timelinePrevChunk":
      case "timelineNextChunk":
      case "timelineFirst":
      case "timelineLast":
      case "timelineExtendPrev":
      case "timelineExtendNext":
      case "timelineExtendPrevFine":
      case "timelineExtendNextFine":
      case "timelineExtendPrevSegment":
      case "timelineExtendNextSegment":
      case "timelineExtendPrevChunk":
      case "timelineExtendNextChunk":
      case "timelineExtendPrevWhole":
      case "timelineExtendNextWhole":
      case "timelineExtendFirst":
      case "timelineExtendLast":
      case "timelinePrevGap":
      case "timelineNextGap":
      case "timelineOpen":
      case "timelineMerge":
      case "timelineClear":
      case "timelineJoinPrev":
      case "timelineSegmentStart":
      case "timelineSegmentEnd":
      case "timelinePrevPage":
      case "timelineNextPage":
      case "timelineExtendSegmentStart":
      case "timelineExtendSegmentEnd":
      case "timelineExtendPrevPage":
      case "timelineExtendNextPage":
      case "boundaryEarlier":
      case "boundaryLater":
      case "boundaryEarlierFine":
      case "boundaryLaterFine":
      case "boundaryPrev":
      case "boundaryNext":
      case "boundaryPrevChunk":
      case "boundaryNextChunk":
      case "boundaryCommit":
        return;
      case "saveAs":
        if (!saving) onSaveAs();
        return;
      case "exportText":
        if (session.document) openExport();
        return;
      case "trimBefore":
      case "trimAfter":
      case "cancelTrim":
        void runTrim(action);
        return;
      case "renameProject":
        if (!session.project || readOnly) return;
        if (nameInQuickMenu) setRenameRequest((n) => n + 1);
        else {
          // 名前の欄はサイドメニューの文書情報にある。出てから開く。
          panel.show("projectInfo");
          window.setTimeout(() => setRenameRequest((n) => n + 1));
        }
        return;
      case "projectInfo":
        if (!session.project) return;
        if (panel.open && panel.tab === "projectInfo") panel.close();
        else panel.show("projectInfo");
        return;
      case "mergeSegments":
        return onSegments((c) => c.mergeBlock ?? setConfirmMerge(c.targets.map((s) => s.id)));
      case "copyWithSpeakers":
        return onSegments((c) => c.noTarget ?? c.copyWithSpeakers());
      case "reRecognizeSegments":
        return onSegments((c) => c.recognizeBlock ?? c.reRecognize());
      case "reRecognizeChunks":
        return onSegments((c) => c.recognizeBlock ?? c.reRecognizeChunks());
      case "cancelReRecognition":
        return onSegments((c) =>
          c.cancelReRecognition ? c.cancelReRecognition() : tr("mainEditor.cancelReRecognitionOnSegments"),
        );
      case "enrollVoiceprint":
        return onSegments(({ targets: [segment, ...rest] }) => {
          if (!segment || rest.length > 0) return tr("mainEditor.enrollVoiceprintOnSegments");
          const rate = session.document?.audio?.sampleRate ?? 16_000;
          const reason = voiceprintEnrollBlocker(segment, rate, hasAudio, locked);
          if (reason) return reason;
          const names = new Map(session.document?.speakers.map((s) => [s.id, s.name] as const));
          const name = primarySpeakerLabel(segment, names);
          setPendingVoiceprint({
            segmentId: segment.id,
            displayName: name === tr("common.unassigned") ? tr("mainEditor.enrollVoiceprintDisplayName") : name,
          });
        });
      case "applySuggestion":
      case "dismissSuggestion":
        resolveSuggestion(action === "applySuggestion");
        return;
      case "changeHistory": {
        const id = targetSegmentIds()[0];
        if (id) openHistory(id);
        return;
      }
      case "changeHistoryAll":
        openHistory(null);
        return;
      case "manageSpeakers":
        panel.show("speakers");
        return;
      case "toggleSpeakerNames":
        toggleSpeakerNames();
        return;
      case "toggleRecording":
        if (recording) setConfirmStop(true);
        else if (!readOnly && !asrRunning && !saving) startRecording();
        return;
      case "pauseRecording":
        if (!recording || (paused && waitingDevice)) return;
        void session.run({ type: paused ? "ResumeRecording" : "PauseRecording" });
        return;
      case "openMiniWindow":
        void backend.openRecorderWindow?.();
        return;
      case "stopRecognition": {
        const asr = session.status?.asr;
        if (asr?.jobId && asr.state !== "cancelling") {
          void session.run({ type: "CancelJob", jobId: asr.jobId });
        }
        return;
      }
      case "stopPlayback":
        if ((session.playback?.mode ?? "stop") !== "stop") {
          void session.run({ type: "SetPlaybackMode", mode: "stop" });
        }
        return;
      case "loopOff":
      case "loopSegment":
      case "loopRange":
        if (!hasAudio) return;
        if (action === "loopRange" && !hasLoopPoints(session.playback)) {
          session.notify(tr("mainEditor.loopRangeNotify"));
          return;
        }
        void session.run({
          type: "SetLoop",
          mode: action === "loopOff" ? "off" : action === "loopSegment" ? "segment" : "range",
        });
        return;
      case "clearLoopPoints":
        if (hasAudio) void session.run({ type: "SetLoopPoints", a: null, b: null });
        return;
      case "replaceOne":
        if (find.open && find.barProps.replaceOpen) find.barProps.onReplaceOne?.();
        else find.openFind(true);
        return;
      case "replaceAll":
        if (find.open && find.barProps.replaceOpen) find.barProps.onReplaceAll?.();
        else find.openFind(true);
        return;
      case "zoomIn":
      case "zoomOut":
        timelineApi.current?.zoomBy(action === "zoomIn" ? 1 : -1);
        return;
      case "zoomReset":
        timelineApi.current?.zoomBy(0);
        return;
      case "toggleTimelineClock":
        toggleTimelineClock();
        return;
      case "bodyLarger":
      case "bodySmaller": {
        const size = getUiPrefs().bodySize + (action === "bodyLarger" ? 1 : -1);
        updateUiPrefs({ bodySize: Math.min(BODY_SIZE_MAX, Math.max(BODY_SIZE_MIN, size)) });
        return;
      }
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
      case "loopFromCaret":
        void playback.toggleLoopFromCaret();
        return;
      case "playFromCaret":
        playback.togglePlayFromCaret();
        return;
      case "slower":
      case "faster":
        playback.stepRate(action === "slower" ? -1 : 1);
        return;
      case "volumeUp":
      case "volumeDown":
        playback.stepVolume(action === "volumeDown" ? -1 : 1);
        return;
      case "togglePlayback":
        playback.togglePlay();
        return;
      case "setLoopA":
      case "setLoopB":
        void playback.setLoopPoint(action === "setLoopA" ? "a" : "b");
        return;
      case "slowPlayback":
        playback.toggleSlowPlayback();
        return;
      case "toggleProofread":
        proofreading.toggleProofread(targetSegmentIds());
        return;
      case "nextUnproofed":
        proofreading.goUnproofed(1);
        return;
      case "prevUnproofed":
        proofreading.goUnproofed(-1);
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
        void exporting.copyAll();
        return;
      case "replaceInText":
        find.openFind(true);
        return;
      case "toggleTheme":
        toggleThemeMode();
        return;
      case "togglePanel":
        panel.toggle();
        return;
      case "focusMode":
        updateUiPrefs({ focusMode: !getUiPrefs().focusMode });
        return;
      case "cyclePlaybackMode":
        playback.cycleLoopMode();
        return;
      case "seekBack":
      case "seekForward":
        playback.seekBy((action === "seekBack" ? -1 : 1) * getUiPrefs().assist.seekSec);
        return;
      case "prevSegmentPlay":
      case "nextSegmentPlay": {
        if (editMode === "timeline") {
          const span = timelineApi.current?.step(action === "prevSegmentPlay" ? -1 : 1);
          if (!span) return;
          void loopSelection.place({ a: Math.round(span.start), b: Math.round(span.end) }).then(() => {
            if (!playing) void session.run({ type: "SetPlaybackMode", mode: "playing" });
          });
          return;
        }
        const at = segments.findIndex((s) => s.id === activeSegmentId);
        const step = action === "prevSegmentPlay" ? -1 : 1;
        const next =
          at < 0 ? segments[0] : segments[Math.max(0, Math.min(segments.length - 1, at + step))];
        if (!next) return;
        goTo(next.id);
        void playback.playFromSegment(next.id);
        return;
      }
      case "chunkStartEarlier":
      case "chunkStartLater":
        if (!spaceHeld.current) edgeMoved();
        timelineApi.current?.nudgeChunkEdge("start", action === "chunkStartEarlier" ? -1 : 1, repeat);
        return;
      case "chunkEndEarlier":
      case "chunkEndLater":
        if (!spaceHeld.current) edgeMoved();
        timelineApi.current?.nudgeChunkEdge("end", action === "chunkEndEarlier" ? -1 : 1, repeat);
        return;
      case "recognizeAsChunk":
        reRecognizeSelection("chunk");
        return;
      case "reRecognizeSelection":
        reRecognizeSelection("join");
        return;
      case "startRecognition":
        if (!hasAudio || asrRunning || saving || recording) return;
        if (engineUnavailable) {
          session.notify(engineUnavailableReason);
          return;
        }
        void runAfterDrafts({ type: "StartRecognition" });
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
        proofreading.goNextReview();
        return;
      case "prevReview":
        proofreading.goPrevReview();
        return;
      case "focusBoundary":
        timelineApi.current?.focusNearestBoundary();
        return;
      case "newChunk":
        timelineApi.current?.openNewChunk();
        return;
      case "findInText":
        find.openFind();
        return;
      case "findNext":
        find.stepFind(1);
        return;
      case "findPrev":
        find.stepFind(-1);
        return;
      case "searchHistory":
        find.openFindList();
        return;
      case "openSettings":
        setSettingsDetail(false);
        setSettingsOpen((v) => !v);
        return;
      case "shortcutList":
        setShowShortcuts((v) => !v);
        return;
      default:
        // どの画面でも効く操作（開く・新規作成・ほかの画面への移動など）。
        onAppCommand?.(action);
    }
  };

  useSpaceKey({
    bindings,
    heldRef: spaceHeld,
    restore: (selection) => textApi.current?.restore(selection),
    onCombo: (combo, repeat) => {
      if (combo === "Space+Escape") return timelineApi.current?.cancelChunkEdge();
      const action = shortcutActionOf(combo, bindings);
      if (action !== "none" && (!repeat || REPEATABLE.has(action))) runShortcut(action, repeat);
    },
    onRelease: () => timelineApi.current?.commitChunkEdge(),
  });

  commandsRef.current = (event: KeyboardEvent) => {
    if (event.defaultPrevented) return;
    // Space は useSpaceKey が扱う。ここへ届くのは、ダイアログのボタンや入力欄の Space。
    if (comboFromEvent(event) === "Space") return;
    // ダイアログが開いている間は、後ろの文書を操作しない。
    if (openModal()) {
      if (isBrowserKey(event)) event.preventDefault();
      return;
    }
    const typing = isTypingTarget(event.target);
    const decision = decideEditKey({
      surface: "window",
      ...keyInput(event, event.isComposing),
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
        find.dismissFind();
      }
      return;
    }
    event.preventDefault();
    runShortcut(decision.action, event.repeat);
  };

  const dark = resolvedScheme(uiPrefs) === "dark";
  const commandState = (id: Parameters<MenuCommands["state"]>[0]): Omit<ReturnType<MenuCommands["state"]>, "icon"> => {
    switch (id) {
      case "undo":
        return {
          disabled: !(session.canUndo || editingDraft) || locked,
          ...(session.undoLabel ? { tip: tr("mainEditor.undoTip", { undoLabel: session.undoLabel }) } : {}),
        };
      case "redo":
        return {
          disabled: !session.canRedo || locked,
          ...(session.redoLabel ? { tip: tr("mainEditor.redoTip", { redoLabel: session.redoLabel }) } : {}),
        };
      case "save":
        return { disabled: locked };
      case "saveAs":
        return { disabled: saving };
      case "copyAll":
      case "copyWithSpeakers":
      case "copySelection":
        return { disabled: !hasContent };
      case "exportText":
        return { disabled: !session.document };
      case "projectInfo":
        return { disabled: !session.project, pressed: panel.open && panel.tab === "projectInfo" };
      case "findInText":
        return { pressed: find.open };
      case "openSettings":
        return { pressed: settingsOpen };
      case "pasteText":
      case "editNote":
      case "toggleProofread":
        return { disabled: locked || !hasContent };
      case "newRecording":
        return { disabled: recording || asrRunning || saving };
      case "reserveRecording":
        return { disabled: !onReserve };
      case "openMiniWindow":
        return { disabled: !backend.openRecorderWindow };
      case "toggleSpeakerNames":
        return { pressed: showSpeakers };
      case "focusMode":
        return { pressed: uiPrefs.focusMode };
      case "toggleTimelineClock":
        return { pressed: uiPrefs.timelineClock };
      case "toggleTheme":
        return { text: dark ? tr("mainEditor.toggleThemeText") : tr("mainEditor.toggleThemeText2") };
      default:
        return {};
    }
  };
  const menuCommands: MenuCommands = {
    state: (id) => ({
      icon: id === "toggleTheme" && dark ? Sun : commandIcon(id),
      ...commandState(id),
    }),
    run: (id) => {
      switch (id) {
        case "findInText":
          return find.open ? find.closeFind(false) : find.openFind();
        case "copySelection":
          return editFromMenu("copy");
        case "pasteText":
          return editFromMenu("paste");
        case "segment":
        case "speakers":
        case "dictionary":
        case "history":
          return panel.show(id);
        case "documentName":
        case "saveState":
          return;
        default:
          return runShortcut(id);
      }
    },
    keyOf: keyOf(bindings),
    remember: () => {
      savedRange.current = textApi.current?.selection() ?? null;
    },
  };
  /** 右クリックから、メニューの割り付けを変える所を開く。 */
  const customizeMenus = () => {
    openDisplaySection();
    setSettingsDetail(true);
    setSettingsOpen(true);
    window.setTimeout(() =>
      window.document.querySelector("[data-menu-editor]")?.scrollIntoView({ block: "center" }),
    );
  };
  const renameProps = {
    name: projectName,
    unsaved: !session.project?.path,
    request: renameRequest,
    onRename: (name: string) => session.run({ type: "RenameProject", name }),
    onDone: () => {
      if (activeSegmentId) returnToText(activeSegmentId);
    },
  };

  return (
    <ShortcutBindingsContext.Provider value={bindings}>
      <div className={styles.shell}>
        <QuickMenu
          projectName={projectName}
          versionNote={versionNote}
          unsaved={renameProps.unsaved}
          onRename={session.project && !readOnly ? renameProps.onRename : undefined}
          renameRequest={renameRequest}
          onRenameDone={renameProps.onDone}
          projectTitle={session.project?.metadata?.title ?? null}
          saveState={saveStateView}
          fileProgress={session.fileProgress}
          saving={saving}
          readOnly={readOnly}
          commands={menuCommands}
          reservation={reservationChip}
          onCustomize={customizeMenus}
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
          // タイムライン編集では、出入りするたびに画面の高さが変わらないように、案内と再生バーにだけ出す。
          locks={editMode === "timeline" ? NO_LOCKS : session.recognitionLocks}
          candidates={session.asrRecoveryCandidates}
          rate={session.document?.audio?.sampleRate ?? 16_000}
          readOnly={readOnly}
          onCommand={runAfterDrafts}
        />
        <div className={`${styles.workspace} ${uiPrefs.focusMode ? styles.focus : ""}`}>
          <div className={styles.column}>
          <div className={styles.editor}>
            {find.open && <FindBar {...find.barProps} />}
            <PlayingHighlight store={stream} segments={segments} active={playing} />
            <Timeline
              document={session.document}
              store={stream}
              caretTime={caretTime}
              zoom={timelineZoom}
              onZoomChange={setTimelineZoom}
              activeSegmentId={activeSegmentId}
              selectedSegments={selectedSegments}
              onSeek={(position) => void playback.seekTo(Math.round(position))}
              onJumpToSegment={jumpToSegment}
              clock={uiPrefs.timelineClock}
              startClock={startClock}
              onToggleClock={toggleTimelineClock}
              onSetStart={readOnly ? undefined : askStartTime}
              scrollRef={timelineScrollRef}
              apiRef={timelineApi}
              readOnly={saving || readOnly}
              recognitionLocks={session.recognitionLocks}
              onMoveBoundary={async (chunkId, edge, to) => {
                let caret: { forget: () => void } | undefined;
                const result = await runOnText(
                  {
                    type: "MoveChunkBoundary",
                    baseDocRevision: latestDocument.current?.docRevision ?? 0,
                    chunkId,
                    edge,
                    to: Math.round(to),
                  },
                  () => {
                    caret = textApi.current?.rememberForUndo();
                  },
                );
                if (result.status === "rejected") caret?.forget();
                return result.status === "rejected"
                  ? result.message || tr("mainEditor.onMoveBoundary")
                  : null;
              }}
              onMoveSegmentBoundary={async (segmentId, to) => {
                const doc = latestDocument.current ?? session.document;
                if (!doc) return tr("mainEditor.onMoveSegmentBoundary");
                const result = await runOnText({
                  type: "MoveSegmentBoundary",
                  baseDocRevision: doc.docRevision,
                  segmentId,
                  to: Math.round(to),
                });
                return result.status === "rejected"
                  ? result.message || tr("mainEditor.onMoveBoundary")
                  : null;
              }}
              onCreateChunk={async (span, text) => {
                const result = await runOnText({
                  type: "CreateChunk",
                  baseDocRevision: latestDocument.current?.docRevision ?? 0,
                  from: span.start,
                  to: span.end,
                  text,
                });
                return result.status === "rejected"
                  ? result.message || tr("mainEditor.onCreateChunk")
                  : null;
              }}
              createBlocked={trimBlocked}
              recognizeBlocked={engineUnavailable ? engineUnavailableReason : null}
              recognizing={asrRunning || saving}
              trimBlocked={trimBlocked}
              onTrim={(keep) => void trimTo(keep)}
              mode={editMode}
              onModeChange={changeEditMode}
              playing={playing}
              playingSegmentId={session.playback?.segmentId ?? null}
              onSelectUnit={onSelectUnit}
              onExitTimeline={(segmentId) => {
                changeEditMode("segment");
                if (segmentId) goTo(segmentId);
                else if (leftAt.current ?? textApi.current?.lastSelection()) returnToText(null);
                else if (activeSegmentId) goTo(activeSegmentId);
              }}
              onMergeSelection={({ segmentIds }) =>
                onTimelineText({ type: "JoinIntoChunk", baseDocRevision: 0, segmentIds })
              }
              onClearRange={({ start, end }) =>
                onTimelineText({
                  type: "ClearRange",
                  baseDocRevision: 0,
                  from: Math.round(start),
                  to: Math.round(end),
                })
              }
              onRecut={recut}
              onSplit={async (at) => {
                if (locked) return tr("common.cannotEditNow");
                const result = await runOnText({ type: "SplitAt", baseDocRevision: 0, at: Math.round(at) });
                return result.status === "rejected" ? result.message : null;
              }}
              onRegistered={(segmentId) =>
                window.document.getElementById(`segment-${segmentId}`)?.scrollIntoView({ block: "nearest" })
              }
              rangeBlocked={
                readOnly
                  ? tr("common.isReadOnly")
                  : recording
                    ? tr("timelineEdit.recording")
                    : hasAudio
                      ? null
                      : tr("common.noAudio")
              }
              onCopySelection={({ segmentIds }) => void exporting.copySegments(segmentIds)}
              onEnterBoundary={leaveText}
              onExitBoundary={() => {
                returnToText(activeSegmentId);
              }}
            />
            <LeaderLines
              document={session.document}
              zoom={timelineZoom}
              timelineRef={timelineScrollRef}
              linked={!playing}
              centering={editMode === "segment"}
              apiRef={leaderApi}
              activeSegmentId={activeSegmentId}
              selectedSegments={selectedSegments}
            />
            <div className={styles.text}>
            <Transcript
              document={session.document}
              partial={session.partial}
              partialRate={partialRate}
              recognizing={asrRunning || recording}
              listening={
                recordingState === "recording" &&
                asrRunning &&
                !engineUnavailable &&
                session.asrSettings?.livePartials === false
                  ? session.status?.engines.live === "ready" ? "ready" : "preparing"
                  : null
              }
              lineHeight={lineHeight}
              onCommand={session.run}
              readOnly={saving || readOnly}
              focusSegmentId={focusSegmentId}
              followSegmentId={asrRunning || recording ? session.followSegmentId : null}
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
              empty={
                !recording && (
                  <EmptyTranscript
                    hasAudio={hasAudio}
                    startBlocked={
                      saving ? tr("mainEditor.recognitionDisabledReason3") : asrRunning ? tr("mainEditor.recognitionDisabledReason") : undefined
                    }
                    recognitionDisabledReason={recognitionDisabledReason}
                    source={SOURCE_TEXT[activeSource(session.inputDevices).kind]}
                    onRecord={startRecording}
                    onReserve={onReserve}
                    onImport={onImportMedia}
                    onRecognize={() => void runAfterDrafts({ type: "StartRecognition" })}
                  />
                )
              }
              onBodyMenu={openCaretMenu}
              banner={
                saveBanner.banner && (
                  <SaveBannerView banner={saveBanner.banner} onClose={saveBanner.close} />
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
            <PlayerBar
              store={stream}
              recording={recording}
              playback={session.playback}
              audio={session.document?.audio ?? null}
              run={runAfterDrafts}
              onAction={runShortcut}
              onSetPoint={(point) => void playback.setLoopPoint(point)}
              activity={
                hasActivity(activity) && (
                  <ActivityControls
                    {...activity}
                    store={stream}
                    sampleRate={session.document?.audio?.sampleRate ?? 16_000}
                    paused={paused}
                    waitingDevice={waitingDevice}
                    run={runAfterDrafts}
                    onAction={runShortcut}
                  />
                )
              }
            />
            </div>
          </div>
        {/* 本文の下に置く（上に出すと、本文が動き、クイックメニューの説明や一覧と重なる）。 */}
        {session.document?.trim && (
          <TrimBar
            document={session.document}
            disabled={trimBlocked !== null}
            onCancel={() => void trimTo(null)}
          />
        )}
          </div>
          <SideMenu
            panel={panel}
            session={session}
            commands={menuCommands}
            nameField={
              !nameInQuickMenu &&
              (readOnly ? projectName : <ProjectName hint={projectName} {...renameProps} />)
            }
            activeSegmentId={activeSegmentId}
            selectedSegmentIds={[...selectedSegments]}
            locked={locked}
            historyBusy={historyFor !== null}
            run={session.run}
            onAction={runShortcut}
            onPlay={(segmentId) => void playback.playFromSegment(segmentId)}
            onEnroll={setPendingVoiceprint}
            onJump={jumpToSegment}
            onExportHistory={(records) => void exporting.exportHistoryCsv(records)}
            onCustomize={customizeMenus}
          />
        </div>
        {exportOpen && (
          <ExportDialog
            segmentCount={session.document?.segments.length ?? 0}
            infoLabels={metadataRows(session.project?.metadata).map((r) => r.label)}
            asksPath={Boolean(backend.writeFile && askExportPath)}
            audioAvailable={Boolean(session.document?.audio) && !recording}
            aacAvailable={Boolean(backend.aacExport)}
            onCancel={() => setExportOpen(false)}
            onConfirm={(choice) => {
              setExportOpen(false);
              void exporting.exportTranscript(choice);
            }}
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
          badge={noticeBadge}
          state={editorStateLabel({
            saving,
            recording,
            locked: session.recognitionLocks.length > 0,
            editing: editingDraft,
            playing,
          })}
        >
          <EditorStatusItems
            store={stream}
            sampleRate={session.document?.audio?.sampleRate ?? 16_000}
            editMode={editMode}
            onToggleMode={hasAudio ? () => runShortcut("toggleEditMode") : undefined}
            reviewCount={proofreading.reviewCount}
            proofread={proofreading.proofread}
            onNextReview={proofreading.goNextReview}
            onNextUnproofed={() => proofreading.goUnproofed(1)}
          />
        </StreamStatusBar>
        {caretMenu && session.document && (
          <EditorCommandMenu
            document={session.document}
            at={caretMenu}
            session={{ run: runAfterDrafts, recognitionLocks: session.recognitionLocks }}
            bindings={bindings}
            paragraphs={paragraphs}
            activeSegmentId={activeSegmentId}
            locked={locked}
            showSpeakers={showSpeakers}
            playback={playback}
            exporting={exporting}
            onClose={closeCaretMenu}
            onReRecognizeSelection={(mode) => {
              closeCaretMenu();
              queueMicrotask(() => reRecognizeSelection(mode));
            }}
            onEdit={editFromMenu}
            onLeave={() => setCaretMenu(null)}
            runOnText={runOnText}
            onToggleProofread={proofreading.toggleProofread}
            onEditNote={setNoteFor}
            onShowHistory={openHistory}
            onAssign={assignSpeaker}
            onCreate={(ids, name) => void createAndAssign(ids, name)}
            onRename={(segmentId) => setNameEditRequest({ segmentId, nonce: Date.now() })}
            onManageSpeakers={() => panel.show("speakers")}
            onToggleShowSpeakers={toggleSpeakerNames}
            onVoiceprint={(segmentId, displayName) =>
              setPendingVoiceprint({ segmentId, displayName })
            }
            onMerge={setConfirmMerge}
            onExport={openExport}
            trimBlocked={trimBlocked}
            onTrim={(action) => {
              closeCaretMenu();
              // 本文の選択が戻ってから、その位置で切り取る。
              queueMicrotask(() => void runTrim(action));
            }}
          />
        )}
        {historyFor && (
          <ChangeHistoryDialog
            segmentId={historyFor.segmentId}
            history={session.changeHistory}
            excerpt={(() => {
              const seg = session.document?.segments.find((s) => s.id === historyFor.segmentId);
              return seg ? graphemeSlice(seg.text, 0, 40) : undefined;
            })()}
            onExportCsv={(records) => void exporting.exportHistoryCsv(records)}
            onJump={(segmentId) => {
              setHistoryFor(null);
              queueMicrotask(() => jumpToSegment(segmentId));
            }}
            onClose={() => {
              const id = historyFor.segmentId;
              setHistoryFor(null);
              returnToText(id);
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
              onDelete={
                segment.heading || segment.note ? () => saveNote(segment.id, "", "") : undefined
              }
              onCancel={() => {
                setNoteFor(null);
                returnToText(segment.id);
              }}
            />
          );
        })()}
        {confirmStop && recording && (
          <StopRecordingDialog
            paused={paused}
            onStop={() => {
              setConfirmStop(false);
              void session.run({ type: "StopRecording" });
            }}
            onPause={() => {
              setConfirmStop(false);
              void session.run({ type: "PauseRecording" });
            }}
            onCancel={() => setConfirmStop(false)}
          />
        )}
        {confirmMerge && (
          <ConfirmDialog
            title={tr("mainEditor.title")}
            body={
              tr("mainEditor.body", { count: confirmMerge.length })
            }
            confirmLabel={tr("mainEditor.confirmLabel")}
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
              adding={pendingVoiceprint.profileId !== undefined}
              sampleRate={session.document.audio?.sampleRate ?? 16_000}
              onCancel={() => {
                setPendingVoiceprint(null);
                resumeText();
              }}
              onConfirm={(displayName) => {
                void session
                  .run({
                    type: "EnrollVoiceprint",
                    profileId: pendingVoiceprint.profileId ?? null,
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
            title={tr("mainEditor.title2")}
            body={
              tr("mainEditor.body2", { from: pendingRename.plan.from, others: pendingRename.plan.others, to: pendingRename.plan.to }) +
              (pendingRename.plan.all.type === "merge"
                ? tr("mainEditor.body3", { from: pendingRename.plan.from, to: pendingRename.plan.to })
                : tr("mainEditor.body4", { from: pendingRename.plan.from, to: pendingRename.plan.to })) +
              tr("mainEditor.body5")
            }
            cancelLabel={tr("common.cancelShort")}
            secondaryLabel={tr("mainEditor.secondaryLabel", { others: pendingRename.plan.others })}
            confirmLabel={tr("mainEditor.confirmLabel2")}
            onCancel={() => {
              closeRename();
              returnToText(pendingRename.segmentIds[0] ?? null);
            }}
            onSecondary={() => {
              applySpeakerChange(pendingRename.segmentIds, pendingRename.plan.all);
              closeRename();
              returnToText(pendingRename.segmentIds[0] ?? null);
            }}
            onConfirm={() => {
              applySpeakerChange(pendingRename.segmentIds, pendingRename.plan.paragraph);
              closeRename();
              returnToText(pendingRename.segmentIds[0] ?? null);
            }}
          />
        )}
        {settingsOpen && (
          <SettingsPanel onClose={() => setSettingsOpen(false)}>
            <AsrSettingsPane
              initialDetail={settingsDetail}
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
