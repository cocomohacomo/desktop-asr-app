import {
  applyPatch,
  type AudioInspectionView,
  type InputDevicesView,
  type KeyBinding,
  type AppDbBackupsView,
  type AsrSettingsView,
  type ChangeRecordView,
  type BackupsView,
  type BatchView,
  type Command,
  type CommandResult,
  type DictionaryTerm,
  type DictionaryView,
  type DocumentView,
  type FeatureEntry,
  type LeftoverView,
  type NoticeLevel,
  type PartialView,
  type PlaybackView,
  type ProjectView,
  type RecentProjectView,
  type RecognitionLock,
  type AsrRecoveryCandidateView,
  type RecoveryView,
  type StatusView,
  type VoiceprintLibraryView,
  type ProjectSearchResult,
} from "@desktop-asr/contract";
import { importDisplaySettings } from "./displayPrefs.ts";
import { useCallback, useEffect, useRef, useState } from "react";
import type { FileProgress } from "./fileProgress.ts";
import type { Backend } from "../backend/index.ts";
import {
  appendNotice,
  noticeFromPayload,
  fadeNotice,
  removeNotice,
} from "./noticeQueue.ts";
import { PartialDisplayBuffer } from "./partialDisplay.ts";
import { createResyncGate } from "./resyncGate.ts";
import { tr } from "../i18n.ts";

export interface NoticeItem {
  id: number;
  level: NoticeLevel;
  code: string;
  message: string;
  /** TermSuggested 用。承諾で AddDictionaryTerm。 */
  term?: string;
  wrong?: string;
  /** 浮かべる時間が過ぎ、件数にだけ残っている。 */
  faded?: boolean;
}

export interface ChangeHistoryState {
  segmentId: string | null;
  records: ChangeRecordView[];
  total: number;
  verified: boolean;
}

export interface DocumentSession {
  document: DocumentView | null;
  status: StatusView | null;
  partial: PartialView | null;
  playback: PlaybackView | null;
  project: ProjectView | null;
  backups: BackupsView | null;
  leftovers: LeftoverView[];
  recoveries: RecoveryView[];
  appDbBackups: AppDbBackupsView | null;
  recentProjects: RecentProjectView[];
  /** ホームの横断検索（本文に語を含むプロジェクト）。最後に届いた結果。 */
  projectSearch: { query: string; results: ProjectSearchResult[] } | null;
  /** 最後に届いた変更履歴（発話ごと、または全体）。 */
  changeHistory: ChangeHistoryState | null;
  asrSettings: AsrSettingsView | null;
  voiceprints: VoiceprintLibraryView | null;
  dictionaries: DictionaryView[];
  dictionaryTerms: {
    dictionaryId: string;
    terms: DictionaryTerm[];
    categories: string[];
  } | null;
  /** 最後に届いた取り込み前の検査結果（APP-09）。 */
  audioInspection: AudioInspectionView | null;
  /** 入力デバイスの一覧と選択（UX-06）。 */
  inputDevices: InputDevicesView | null;
  /** キー割り当ての変更（既定から変えた操作だけ, UX-11）。 */
  keyBindings: KeyBinding[];
  /** 開く・保存の途中だけ。 */
  fileProgress: FileProgress | null;
  features: FeatureEntry[];
  batch: BatchView | null;
  recognitionLocks: RecognitionLock[];
  /** 中断された認識の復旧候補（開いているプロジェクトの分）。 */
  asrRecoveryCandidates: AsrRecoveryCandidateView[];
  notices: NoticeItem[];
  /** FinalCommitted で追従する Segment（利用者がスクロール中は UI が無視）。 */
  followSegmentId: string | null;
  canUndo: boolean;
  canRedo: boolean;
  undoLabel: string | null;
  redoLabel: string | null;
  coreVersion: string | null;
  lastResult: CommandResult | null;
  dismissNotice: (id: number) => void;
  /** 浮かべる時間が過ぎた。 */
  fadeNotice: (id: number) => void;
  /** UI だけの短い知らせ（コピーした・書き出した など）。 */
  notify: (message: string, level?: "info" | "warning" | "error") => void;
  clearFollowSegment: () => void;
  run: (command: Command) => Promise<CommandResult>;
}

/** Backend イベントを購読し、文書・状態を React に載せる。 */
export function useDocumentSession(backend: Backend): DocumentSession {
  const [document, setDocument] = useState<DocumentView | null>(null);
  const [status, setStatus] = useState<StatusView | null>(null);
  const [partial, setPartial] = useState<PartialView | null>(null);
  const [playback, setPlayback] = useState<PlaybackView | null>(null);
  const [project, setProject] = useState<ProjectView | null>(null);
  const [backups, setBackups] = useState<BackupsView | null>(null);
  const [leftovers, setLeftovers] = useState<LeftoverView[]>([]);
  const [recoveries, setRecoveries] = useState<RecoveryView[]>([]);
  const [appDbBackups, setAppDbBackups] = useState<AppDbBackupsView | null>(
    null,
  );
  const [asrSettings, setAsrSettings] = useState<AsrSettingsView | null>(null);
  const [voiceprints, setVoiceprints] = useState<VoiceprintLibraryView | null>(
    null,
  );
  const [dictionaries, setDictionaries] = useState<DictionaryView[]>([]);
  const [dictionaryTerms, setDictionaryTerms] = useState<{
    dictionaryId: string;
    terms: DictionaryTerm[];
    categories: string[];
  } | null>(null);
  const [features, setFeatures] = useState<FeatureEntry[]>([]);
  const [audioInspection, setAudioInspection] =
    useState<AudioInspectionView | null>(null);
  const [inputDevices, setInputDevices] = useState<InputDevicesView | null>(
    null,
  );
  const [fileProgress, setFileProgress] = useState<FileProgress | null>(null);
  const [keyBindings, setKeyBindings] = useState<KeyBinding[]>([]);
  const [batch, setBatch] = useState<BatchView | null>(null);
  const [asrRecoveryCandidates, setAsrRecoveryCandidates] = useState<
    AsrRecoveryCandidateView[]
  >([]);
  const [recognitionLocks, setRecognitionLocks] = useState<RecognitionLock[]>(
    [],
  );
  const [notices, setNotices] = useState<NoticeItem[]>([]);
  const [recentProjects, setRecentProjects] = useState<RecentProjectView[]>([]);
  const [projectSearch, setProjectSearch] = useState<DocumentSession["projectSearch"]>(null);
  const [changeHistory, setChangeHistory] = useState<ChangeHistoryState | null>(null);
  const [followSegmentId, setFollowSegmentId] = useState<string | null>(null);
  const [canUndo, setCanUndo] = useState(false);
  const [canRedo, setCanRedo] = useState(false);
  const [undoLabel, setUndoLabel] = useState<string | null>(null);
  const [redoLabel, setRedoLabel] = useState<string | null>(null);
  const [coreVersion, setCoreVersion] = useState<string | null>(null);
  const [lastResult, setLastResult] = useState<CommandResult | null>(null);
  const partialBuffer = useRef(new PartialDisplayBuffer());
  const partialRaf = useRef<number | null>(null);
  const noticeSerial = useRef(1);
  const documentRef = useRef<DocumentView | null>(null);

  useEffect(() => {
    void backend.contractVersion().then(setCoreVersion);
    const flushPartial = () => {
      partialRaf.current = null;
      setPartial(partialBuffer.current.takeForPaint());
    };
    const schedulePartial = () => {
      if (!partialBuffer.current.markScheduled()) return;
      partialRaf.current = requestAnimationFrame(flushPartial);
    };

    // 取り直しは同時に 1 回だけ（G-01）。
    const resync = createResyncGate(() =>
      backend.invoke({ type: "GetDocumentSnapshot" }),
    );

    const unsubscribe = backend.subscribe((event) => {
      switch (event.type) {
        case "DocumentSnapshot":
          resync.settled();
          documentRef.current = event.document;
          setDocument(event.document);
          break;
        case "DocumentPatch": {
          if (resync.pending()) break;
          const current = documentRef.current;
          const next = current ? applyPatch(current, event.patch) : null;
          if (!next) {
            resync.request();
            break;
          }
          documentRef.current = next;
          setDocument(next);
          break;
        }
        case "StatusChanged":
          setStatus(event.status);
          break;
        case "PartialUpdated":
          partialBuffer.current.push(event.partial);
          schedulePartial();
          break;
        case "PartialCleared":
          partialBuffer.current.clear(event.jobId);
          schedulePartial();
          break;
        case "PlaybackStateChanged":
          setPlayback(event.playback);
          break;
        case "ProjectChanged":
          setProject(event.project);
          break;
        case "BackupsChanged":
          setBackups(event.backups);
          break;
        case "LeftoversChanged":
          setLeftovers(event.leftovers);
          break;
        case "RecoveriesChanged":
          setRecoveries(event.recoveries);
          break;
        case "AppDbBackupsChanged":
          setAppDbBackups(event.backups);
          break;
        case "ProjectSearchResults":
          setProjectSearch({ query: event.query, results: event.results });
          break;
        case "ChangeHistory":
          setChangeHistory({
            segmentId: event.segmentId ?? null,
            records: event.records,
            total: event.total,
            verified: event.verified,
          });
          break;
        case "RecentProjectsChanged":
          setRecentProjects(event.projects);
          break;
        case "AsrSettingsChanged":
          setAsrSettings(event.settings);
          break;
        case "VoiceprintsChanged":
          setVoiceprints(event.voiceprints);
          break;
        case "DictionariesChanged":
          setDictionaries(event.dictionaries);
          break;
        case "DictionaryTerms":
          setDictionaryTerms({
            dictionaryId: event.dictionaryId,
            terms: event.terms,
            categories: event.categories,
          });
          break;
        case "FeatureStates":
          setFeatures(event.features);
          break;
        case "AudioInspected":
          setAudioInspection(event.inspection);
          break;
        case "InputDevicesChanged":
          setInputDevices(event.devices);
          break;
        case "DisplaySettingsImported":
          importDisplaySettings(event.display);
          break;
        case "KeyBindingsChanged":
          setKeyBindings(event.bindings);
          break;
        case "FileProgressChanged": {
          const { operation, progress } = event;
          setFileProgress((current) =>
            progress
              ? { operation, ...progress }
              : current?.operation === operation ? null : current,
          );
          break;
        }
        case "TermSuggested": {
          const id = noticeSerial.current;
          noticeSerial.current += 1;
          // 同じ候補（置換で何か所も直したときなど）は本文も同じなので、1 つにまとまる。
          const { term, wrong } = event;
          setNotices((current) =>
            appendNotice(current, {
              id,
              level: "info",
              code: "termSuggested",
              message: tr("useDocumentSession.termSuggestedMessage", { wrong, term }),
              term,
              wrong,
            }),
          );
          break;
        }
        case "FinalCommitted": {
          const last = event.segmentIds.at(-1);
          if (last) setFollowSegmentId(last);
          break;
        }
        case "BatchChanged":
          setBatch(event.batch);
          break;
        case "RecognitionLockChanged":
          setRecognitionLocks(event.locks);
          break;
        case "AsrRecoveryCandidatesChanged":
          setAsrRecoveryCandidates(event.candidates);
          break;
        case "Notice": {
          const id = noticeSerial.current;
          noticeSerial.current += 1;
          // 同じ知らせが重なって届いても 1 件だけ出す。
          setNotices((current) =>
            appendNotice(current, noticeFromPayload(id, event)),
          );
          break;
        }
        case "UndoStateChanged":
          setCanUndo(event.canUndo);
          setCanRedo(event.canRedo);
          setUndoLabel(event.undoLabel);
          setRedoLabel(event.redoLabel);
          break;
        default:
          break;
      }
    });

    return () => {
      unsubscribe();
      if (partialRaf.current != null) {
        cancelAnimationFrame(partialRaf.current);
        // 「描く予定がある」という印も捨てる。残すと、つなぎ直した後に途中の文字が描かれない。
        partialBuffer.current = new PartialDisplayBuffer();
      }
    };
  }, [backend]);

  const run = useCallback(
    async (command: Command) => {
      // コアへ届かなかった（通信の失敗など）ときも、断られたのと同じに扱う。呼び出し側は例外を
      // 受けないので、入力の復元や後片付けが飛ばない。
      const result = await backend.invoke(command).catch((error: unknown): CommandResult => {
        console.error(tr("useDocumentSession.resultError", { type: command.type }), error);
        return {
          status: "rejected",
          code: "FeatureUnavailable",
          message: tr("useDocumentSession.featureUnavailableMessage"),
        };
      });
      setLastResult(result);
      return result;
    },
    [backend],
  );

  const notify = useCallback(
    (message: string, level: "info" | "warning" | "error" = "info") => {
      const id = noticeSerial.current;
      noticeSerial.current += 1;
      setNotices((current) =>
        appendNotice(current, noticeFromPayload(id, { level, code: "ui", message })),
      );
    },
    [],
  );
  const onNoticeFaded = useCallback((id: number) => {
    setNotices((current) => fadeNotice(current, id));
  }, []);
  const dismissNotice = useCallback((id: number) => {
    setNotices((current) => removeNotice(current, id));
  }, []);

  const clearFollowSegment = useCallback(() => {
    setFollowSegmentId(null);
  }, []);

  return {
    document,
    status,
    partial,
    playback,
    project,
    backups,
    leftovers,
    recoveries,
    appDbBackups,
    recentProjects,
    projectSearch,
    changeHistory,
    asrSettings,
    voiceprints,
    dictionaries,
    dictionaryTerms,
    audioInspection,
    inputDevices,
    keyBindings,
    fileProgress,
    features,
    batch,
    recognitionLocks,
    notify,
    notices,
    followSegmentId,
    canUndo,
    canRedo,
    undoLabel,
    redoLabel,
    coreVersion,
    lastResult,
    dismissNotice,
    fadeNotice: onNoticeFaded,
    asrRecoveryCandidates,
    clearFollowSegment,
    run,
  };
}
