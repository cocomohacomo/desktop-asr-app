import { ExportDialog, type ExportChoice } from "../components/ExportDialog.tsx";
import { downloadBytes } from "./download.ts";
import type {
  LeftoverView,
  RecordingState,
  RecoveryView,
} from "@desktop-asr/contract";
import { Captions, Mic, PictureInPicture2, Square } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import type { Backend } from "../backend/index.ts";
import { AppHeader, type HeaderSaveState } from "../components/AppHeader.tsx";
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
import { EXPORT_FORMATS, buildExport, speakerBlocks, toSpeakerText } from "./transcriptExport.ts";
import { AsrJobsBar } from "../components/AsrJobsBar.tsx";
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
import { findMatches, stepMatch } from "./findInText.ts";
import { segmentSpeakerKey } from "./paragraphs.ts";
import {
  planSpeakerRename,
  type SpeakerChange,
  type SpeakerRenamePlan,
} from "./speakerRename.ts";
import { ConfirmDialog } from "../components/ConfirmDialog.tsx";
import {
  nextPlaybackMode,
  playbackUiMode,
} from "./playbackMode.ts";
import { Transcript } from "../components/Transcript.tsx";
import { loadTimelineZoom } from "./timelineView.ts";
import {
  editorStateLabel,
  nextSaveBanner,
  SAVE_BANNER_TEXT,
  type SaveBanner,
  type SaveSnapshot,
} from "./editorState.ts";
import { formatClock, formatShort } from "./format.ts";
import { graphemeSlice } from "./textOffsets.ts";
import type { NoticeAction } from "./noticeGuide.ts";
import { ShortcutBindingsContext } from "./shortcutHints.tsx";
import transcriptStyles from "../components/Transcript.module.css";
import styles from "./MainEditor.module.css";
import { decideEditKey } from "./editKeyPolicy.ts";
import {
  keysLabel,
  resolveBindings,
  isCleanSegmentTarget,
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
}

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
  const savedRange = useRef<Range | null>(null);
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
  const [saveBanner, setSaveBanner] = useState<SaveBanner | null>(null);
  const previousSave = useRef<SaveSnapshot | undefined>(undefined);
  const saveState = session.status?.save.state;
  const lastSavedAt = session.status?.save.lastSavedAt;
  useEffect(() => {
    if (saveState === undefined) return;
    // 失敗の理由はコアの Notice（saveFailed / saveConflict）の本文。
    const failure = [...session.notices]
      .reverse()
      .find((n) => n.code === "saveFailed" || n.code === "saveConflict");
    const next = { state: saveState, lastSavedAt };
    setSaveBanner((current) =>
      nextSaveBanner(
        current,
        previousSave.current,
        next,
        failure?.message ?? null,
      ),
    );
    previousSave.current = next;
  }, [saveState, lastSavedAt, session.notices]);
  const recording = session.status?.recording.state === "recording";
  const saving = session.status?.save.state === "saving";
  const asrRunning = session.status?.asr.state === "running";
  const engineUnavailable = session.status?.engines.live === "error";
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


  const playing = session.playback?.mode === "segmentLoop";
  const recognitionDisabledReason = readOnly
    ? (session.project?.readOnly ?? "読み取り専用です")
    : engineUnavailable
      ? "認識エンジンが使えません"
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
            ? "録音を止める"
            : activeSource(session.inputDevices).kind === "loopback"
              ? "録音を始める（PC の音）"
              : "録音を始める（マイク）"
        }
        outlined
        tone="recording"
        pressed={recording}
        disabled={readOnly || (!recording && (asrRunning || saving))}
        onClick={() =>
          void session.run({
            type: recording ? "StopRecording" : "StartRecording",
          })
        }
      />
      {backend.openRecorderWindow && (
        <IconButton
          icon={PictureInPicture2}
          label="録音のミニウィンドウを開く（常に手前に表示）"
          onClick={() => void backend.openRecorderWindow?.()}
        />
      )}
      <IconButton
        icon={Captions}
        label={
          recognitionDisabledReason ??
          `文字起こし（${keysLabel(bindings, "startRecognition")}）`
        }
        disabled={recognitionDisabledReason !== undefined}
        onClick={() => void session.run({ type: "StartRecognition" })}
      />
      <PlaybackControls playback={session.playback} onCommand={session.run} />
    </>
  );

  const saveStateView: HeaderSaveState =
    session.status?.save.state === "saving"
      ? "saving"
      : session.status?.save.state === "failed"
        ? "failed"
        : session.status?.save.state === "dirty"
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
    void session.run({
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
      void session.run({
        type: "MergeSpeakers",
        baseDocRevision: doc.docRevision,
        sourceId: change.sourceId,
        targetId: change.targetId,
      });
    }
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

  const startLoopAt = async (segmentId: string | null) => {
    const id = segmentId ?? segments[0]?.id ?? null;
    if (!id || !hasAudio) return;
    const loop = await session.run({ type: "SetLoopSegment", segmentId: id });
    if (loop.status === "rejected") return;
    await session.run({ type: "SetPlaybackMode", mode: "segmentLoop" });
  };

  const openCaretMenu = () => {
    const selection = window.getSelection();
    const range =
      selection && selection.rangeCount > 0 ? selection.getRangeAt(0) : null;
    savedRange.current = range?.cloneRange() ?? null;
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

  const findMatchesList = useMemo(
    () => findMatches(segments, find.query),
    [find.query, segments],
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
        hit: graphemeSlice(text, m.from, m.to),
        after: graphemeSlice(text, m.to, m.to + 24),
      };
    });
  }, [findList, findMatchesList, segments, session.document?.audio?.sampleRate]);
  /** 検索バーを開く前の本文の選択（一致を選ばずに閉じたら戻す）。 */
  const findSavedRange = useRef<Range | null>(null);
  const restoreRange = (range: Range | null) => {
    if (!range) return;
    const host = (
      range.startContainer instanceof Element
        ? range.startContainer
        : range.startContainer.parentElement
    )?.closest<HTMLElement>("[data-segment-text]");
    if (!host?.isConnected) return;
    host.focus({ preventScroll: true });
    const selection = window.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
  };
  const showMatch = (index: number) => {
    const match = findMatchesList[index];
    setFind((f) => ({ ...f, index }));
    if (!match) return;
    window.document
      .getElementById(`segment-${match.segmentId}`)
      ?.scrollIntoView({ block: "center" });
  };
  const stepFind = (direction: 1 | -1) => {
    if (find.query === "") {
      openFind();
      return;
    }
    if (!find.open) setFind((f) => ({ ...f, open: true }));
    const next = stepMatch(
      findMatchesList,
      find.index,
      direction,
      segments.map((s) => s.id),
      activeSegmentId,
    );
    if (next >= 0) showMatch(next);
  };
  const openFind = () => {
    const current = window.getSelection();
    if (current && current.rangeCount > 0 && !find.open) {
      findSavedRange.current = current.getRangeAt(0).cloneRange();
    }
    const selected = current?.toString() ?? "";
    const query =
      selected && !selected.includes("\n") && selected.length <= 100
        ? selected
        : find.query;
    setFind({ open: true, query, index: -1 });
    queueMicrotask(() => {
      findInputRef.current?.focus();
      findInputRef.current?.select();
    });
  };
  const closeFind = (select: boolean) => {
    const match = findMatchesList[find.index];
    const saved = findSavedRange.current;
    findSavedRange.current = null;
    setFind((f) => ({ ...f, open: false }));
    if (!select || !match) {
      restoreRange(saved);
      return;
    }
    const range = matchRange(match);
    const host = window.document.querySelector<HTMLElement>(
      `[data-segment-text="${CSS.escape(match.segmentId)}"]`,
    );
    if (!range || !host) return;
    host.focus({ preventScroll: true });
    const selection = window.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
    setActiveSegmentId(match.segmentId);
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

  const runShortcut = (action: ShortcutAction) => {
    const playingNow = session.playback?.mode === "segmentLoop";
    const rate = session.document?.audio?.sampleRate ?? 16_000;
    switch (action) {
      case "save":
        onSave();
        return;
      case "undo":
        void session.run({ type: "Undo" });
        return;
      case "redo":
        void session.run({ type: "Redo" });
        return;
      case "home":
        onGoHome();
        return;
      case "togglePlayback":
        if (playingNow) void session.run({ type: "SetPlaybackMode", mode: "stop" });
        else void startLoopAt(activeSegmentId);
        return;
      case "cyclePlaybackMode": {
        const next = nextPlaybackMode(playbackUiMode(session.playback?.mode));
        if (next === "segmentLoop") void startLoopAt(activeSegmentId);
        else void session.run({ type: "SetPlaybackMode", mode: "stop" });
        return;
      }
      case "seekBack":
      case "seekForward": {
        const total = session.document?.audio?.totalSamples ?? 0;
        const delta = (action === "seekBack" ? -3 : 3) * rate;
        const position = Math.max(
          0,
          Math.min(total, Math.round(stream.get().playbackPosition + delta)),
        );
        void session.run({ type: "Seek", position });
        return;
      }
      case "prevSegmentPlay":
      case "nextSegmentPlay": {
        const at = segments.findIndex((s) => s.id === activeSegmentId);
        const step = action === "prevSegmentPlay" ? -1 : 1;
        const next =
          at < 0 ? segments[0] : segments[Math.max(0, Math.min(segments.length - 1, at + step))];
        if (!next) return;
        jumpToSegment(next.id);
        setActiveSegmentId(next.id);
        void startLoopAt(next.id);
        return;
      }
      case "startRecognition":
        if (!hasAudio || asrRunning || engineUnavailable || saving || recording) {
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
      commandCombo: isCommandCombo(event),
      readOnly: false,
      shortcut: shortcutActionFromEvent(event, bindings),
      atStart: false,
      atEnd: false,
    });
    if (decision.type !== "shortcut") return;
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
          saveState={saveStateView}
          canUndo={session.canUndo}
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
          onUndo={() => void session.run({ type: "Undo" })}
          onRedo={() => void session.run({ type: "Redo" })}
          onGoHome={onGoHome}
          onToggleSearch={() => (find.open ? closeFind(false) : openFind())}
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
        <div className={styles.editor}>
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
            />
          )}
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
              const result = await session.run({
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
              if (activeSegmentId) jumpToSegment(activeSegmentId);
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
              selectedSegments={selectedSegments}
              onSelectedSegmentsChange={setSelectedSegments}
              onRenameParagraph={renameParagraph}
              nameEditRequest={nameEditRequest}
              showSpeakers={showSpeakers}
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
                if (
                  session.playback?.mode === "segmentLoop" &&
                  segmentId &&
                  session.playback.segmentId !== segmentId
                ) {
                  void session.run({
                    type: "SetLoopSegment",
                    segmentId,
                  });
                }
              }}
            />
        </div>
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
                playing={session.playback?.mode === "segmentLoop"}
                showSpeakers={showSpeakers}
                voiceprintBlocker={
                  single
                    ? voiceprintEnrollBlocker(single, rate, hasAudio, readOnly || saving)
                    : "発話を 1 件だけ選んでください"
                }
                keys={{
                  playback: bindings.togglePlayback[0] ?? "",
                  rename: bindings.renameSpeaker[0] ?? "",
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
                  if (session.playback?.mode === "segmentLoop") {
                    void session.run({ type: "SetPlaybackMode", mode: "stop" });
                  } else void startLoopAt(ids[0] ?? activeSegmentId);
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
                  const all = document.segments;
                  let list = targets;
                  if (scope === "all") list = all;
                  else if (targets.length === 1) {
                    // キャレットだけなら、その段落（同じ話者が続くところ）。
                    const label = (s: (typeof all)[number]) => primarySpeakerLabel(s, names);
                    const at = all.findIndex((s) => s.id === targets[0]!.id);
                    let lo = at;
                    let hi = at;
                    while (lo > 0 && label(all[lo - 1]!) === label(all[at]!)) lo -= 1;
                    while (hi < all.length - 1 && label(all[hi + 1]!) === label(all[at]!)) hi += 1;
                    list = all.slice(lo, hi + 1);
                  }
                  const text = toSpeakerText(speakerBlocks(list, names), rate);
                  void navigator.clipboard?.writeText(text).then(
                    () => session.notify(scope === "all" ? "全文を話者つきでコピーしました" : "話者つきでコピーしました"),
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
                  void session.run({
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
              void session.run({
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
