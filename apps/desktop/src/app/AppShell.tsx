import {
  isBrowserKey,
  isCommandCombo,
  isTypingTarget,
  resolveBindings,
  shortcutActionFromEvent,
  type AppAction,
} from "./keyboardShortcuts.ts";
import { toggleThemeMode } from "./appearance.ts";
import {
  CONTRACT_VERSION,
  type Command,
  type CommandResult,
  type RejectCode,
  type StatusView,
} from "@desktop-asr/contract";
import { useEffect, useMemo, useRef, useState } from "react";
import type { Backend, PathKind } from "../backend/index.ts";
import { BatchScreen } from "../components/BatchScreen.tsx";
import { ConfirmDialog } from "../components/ConfirmDialog.tsx";
import { HomeScreen } from "../components/HomeScreen.tsx";
import type { MediaKind } from "../components/HomeNewProject.tsx";
import { emptyMetadata } from "./projectMetadata.ts";
import {
  LibrariesScreen,
  type LibraryTab,
} from "../components/LibrariesScreen.tsx";
import { NoticeBadge, NoticeStack, type NoticeHandlers } from "../components/NoticeStack.tsx";
import { acceptTermSuggestion } from "./termSuggestion.ts";
import { FilePickerDialog } from "../components/FilePickerDialog.tsx";
import { PromptDialog } from "../components/PromptDialog.tsx";
import { PICKER_META, pickerInitialPath, type PickerKind } from "./pathKinds.ts";
import type { WorkspaceNavHandlers } from "../components/WorkspaceShell.tsx";
import { joinPath, resolveImportFolder, suggestedProjectName } from "./importFlow.ts";
import { MainEditor } from "./MainEditor.tsx";
import { startupPhase } from "./startupPhase.ts";
import { TrimSaveDialog, type TrimSavePurpose } from "../components/TrimSaveDialog.tsx";
import { runSaveFlow } from "./saveFlow.ts";
import { chooseSaveAsPath, trimSaveResult } from "./trimSave.ts";
import { runWithUnsavedConfirm, type UnsavedDecision } from "./unsavedFlow.ts";
import { useDocumentSession } from "./useDocumentSession.ts";
import { useWindowFrame, WindowFrameContext } from "./windowFrame.ts";
import { openModal, useModalFocus } from "./useModalFocus.ts";
import { useWindowStatus } from "./useWindowStatus.ts";
import { closeRequestHandler, saveThenClose } from "./closeFlow.ts";
import { ReservationChip } from "../components/ReservationChip.tsx";
import { ReservationDialog } from "../components/ReservationDialog.tsx";
import { describeReservation, formatWhen, rescueName, saveSettled } from "./reservation.ts";
import { useReservation } from "./useReservation.ts";
import { closeBlockers, recordingActive } from "./windowStatus.ts";
import { PASSPHRASE_MIN } from "./limits.ts";
import { ShortcutBindingsContext } from "./shortcutHints.tsx";
import { tr } from "../i18n.ts";

export interface AppShellProps {
  backend: Backend;
  initialScreen?: "home" | "editor" | "libraries" | "batch";
}

type PromptKind =
  | {
      type: PickerKind;
      suggested?: string;
      filter?: { label: string; extensions: readonly string[] } | null;
    }
  | { type: "passphrase"; purpose: "backup" | "restore" }
  | null;

type Screen = "home" | "editor" | "libraries" | "batch";

/** 入力欄の種類 → OS のダイアログの種類。 */
const PATH_KINDS = {
  open: "openProject",
  import: "importAudio",
  importVideo: "importVideo",
  importMedia: "importMedia",
  saveAs: "saveProject",
  exportSettings: "exportSettings",
  importSettings: "importSettings",
  exportKeyBindings: "exportKeyBindings",
  importKeyBindings: "importKeyBindings",
  batchPaths: "batchAudio",
  batchOutput: "batchOutput",
  relocate: "relocateAudio",
} as const satisfies Record<string, PathKind>;

/**
 * ホーム / 編集 / ライブラリを切り替えるアプリ殻。
 */
/** 予約の録音を始める前に、保存や文字起こしの停止を待つ長さ（ms）。 */
const RESERVE_WAIT_MS = 120_000;

/** 画面側で扱うので、知らせに出さない断り。 */
const QUIET_REJECTIONS: ReadonlySet<RejectCode> = new Set<RejectCode>([
  "UnsavedChanges",
  "UnknownVoiceprint",
]);

export function AppShell({ backend, initialScreen = "home" }: AppShellProps) {
  const session = useDocumentSession(backend);
  useWindowStatus(backend, {
    status: session.status,
    batch: session.batch,
    sampleRate: session.document?.audio?.sampleRate ?? 16_000,
    playing: session.playback?.mode === "playing",
    notify: session.notify,
  });
  const [screen, setScreen] = useState<Screen>(initialScreen);
  // ミニウィンドウなど編集画面の外から録音が始まったら、本文が見える編集画面へ移る。
  const recordingState = session.status?.recording.state ?? "idle";
  const previousRecording = useRef(recordingState);
  useModalFocus();
  useWindowFrame(backend.windowFrame);
  useEffect(() => {
    const was = previousRecording.current;
    previousRecording.current = recordingState;
    const started =
      (recordingState === "starting" ||
        recordingState === "recording" ||
        recordingState === "paused") &&
      (was === "idle" || was === "error");
    if (!started) return;
    setScreen((current) => (current === "home" ? "editor" : current));
  }, [recordingState]);
  // 主のウィンドウを閉じる前の確認（録音中・未保存・バッチの残り）。
  const [closeReasons, setCloseReasons] = useState<string[] | null>(null);
  const [closeBusy, setCloseBusy] = useState(false);
  const [closeError, setCloseError] = useState<string | null>(null);
  const closeState = useRef({ status: session.status, batch: session.batch });
  closeState.current = { status: session.status, batch: session.batch };
  // 状態が条件を満たすのを待つ（保存して終了: 録音の停止・保存の完了）。
  const statusWaiters = useRef<
    {
      predicate: (status: StatusView) => boolean;
      resolve: (status: StatusView) => void;
    }[]
  >([]);
  useEffect(() => {
    const status = session.status;
    if (!status) return;
    statusWaiters.current = statusWaiters.current.filter((waiter) => {
      if (!waiter.predicate(status)) return true;
      waiter.resolve(status);
      return false;
    });
  }, [session.status]);
  /** `limit`（ms）を過ぎたら、待つのをやめて失敗にする。 */
  const waitForStatus = (predicate: (status: StatusView) => boolean, limit?: number) =>
    new Promise<StatusView>((resolve, reject) => {
      const now = closeState.current.status;
      if (now && predicate(now)) return resolve(now);
      let timer = 0;
      const waiter = {
        predicate,
        resolve: (status: StatusView) => {
          window.clearTimeout(timer);
          resolve(status);
        },
      };
      statusWaiters.current.push(waiter);
      if (limit === undefined) return;
      timer = window.setTimeout(() => {
        statusWaiters.current = statusWaiters.current.filter((w) => w !== waiter);
        reject(new Error(tr("appShell.waitForError")));
      }, limit);
    });
  /** 本文の未確定の入力を確定する関数（編集画面が出ているときだけ入る）。 */
  const commitDraftsRef = useRef<(() => Promise<boolean>) | null>(null);
  /** 未確定の入力を確定してから進む（入力したまま保存・終了・移動しても失わない）。断られたら進まない。 */
  const afterDrafts = (next: () => void) => {
    void (commitDraftsRef.current?.() ?? Promise.resolve(true)).then((ok) => {
      if (ok) next();
    });
  };
  const documentRef = useRef(session.document);
  documentRef.current = session.document;
  const locksRef = useRef(session.recognitionLocks);
  locksRef.current = session.recognitionLocks;
  const projectNameRef = useRef(tr("common.untitled"));
  projectNameRef.current = session.project?.name ?? tr("common.untitled");
  const { supported: canReserve, reservation, reserve } = useReservation(backend, {
    status: () => closeState.current.status,
    // 終わらないものを待ち続けて、録音を逃さない。
    waitFor: (predicate) => waitForStatus(predicate, RESERVE_WAIT_MS),
    run: session.run,
    commitDrafts: async () => (await commitDraftsRef.current?.()) ?? true,
    trimmed: () => Boolean(documentRef.current?.trim),
    jobs: () => locksRef.current.map((lock) => lock.jobId),
    rescuePath: async () => {
      const folder = (await backend.documentsDir?.()) ?? "C:/Users/mock/Documents";
      return joinPath(folder, rescueName(projectNameRef.current, Date.now()));
    },
    recording: recordingActive(recordingState),
    onStarted: () => setScreen("editor"),
    notify: session.notify,
  });
  const reservationRef = useRef(reservation);
  reservationRef.current = reservation;
  const [reserveOpen, setReserveOpen] = useState(false);
  const reservationChip = reservation && !reservation.started && (
    <ReservationChip reservation={reservation} onOpen={() => setReserveOpen(true)} />
  );
  const bindings = useMemo(() => resolveBindings(session.keyBindings), [session.keyBindings]);
  const appCommandRef = useRef<(action: AppAction) => void>(() => {});
  // 編集画面のほかでも、どの画面でも効く操作のキーを受ける（編集画面は自前で受ける）。
  // 読み込み直しや印刷など、ブラウザの部品のキーで画面を失わないようにもする。
  useEffect(() => {
    if (screen === "editor") return undefined;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      const action = shortcutActionFromEvent(event, bindings, ["app"]);
      const typing = isTypingTarget(event.target) && !isCommandCombo(event);
      if (action !== "none" && !typing && !event.isComposing && !openModal()) {
        event.preventDefault();
        if (!event.repeat) appCommandRef.current(action as AppAction);
      } else if (isBrowserKey(event)) event.preventDefault();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [screen, bindings]);
  const { notify } = session;
  useEffect(() => {
    if (!backend.onCloseRequested) return undefined;
    return backend.onCloseRequested(
      closeRequestHandler({
        commitDrafts: async () => (await commitDraftsRef.current?.()) ?? true,
        blockers: () => {
          const r = reservationRef.current;
          return closeBlockers(
            closeState.current.status,
            closeState.current.batch,
            r && !r.started ? formatWhen(r.startAt, Date.now()) : null,
          );
        },
        close: () => void backend.confirmClose?.(),
        confirm: setCloseReasons,
        warn: (message) => notify(message, "warning"),
      }),
    );
  }, [backend, notify]);
  /**
   * ワークスペースの画面（状態バーが無い）からの操作: 断られたら知らせに出す。
   * 画面側で扱う理由（未保存の確認・声紋の読み直し）は出さない。
   */
  const runReported = async (command: Command): Promise<CommandResult> => {
    const result = await session.run(command);
    if (result.status === "rejected" && !QUIET_REJECTIONS.has(result.code)) {
      session.notify(result.message, "warning");
    }
    return result;
  };
  const [asrSettingsRequest, setAsrSettingsRequest] = useState(0);
  const [projectInfoRequest, setProjectInfoRequest] = useState(0);
  const [libraryTab, setLibraryTab] = useState<LibraryTab>("voiceprints");
  const [returnScreen, setReturnScreen] = useState<Screen>("home");
  const [unsavedResolver, setUnsavedResolver] = useState<
    ((decision: UnsavedDecision) => void) | null
  >(null);
  const [prompt, setPrompt] = useState<PromptKind>(null);
  const [promptResolver, setPromptResolver] = useState<
    ((value: string | null) => void) | null
  >(null);

  useEffect(() => {
    const name = new URLSearchParams(window.location.search).get("scenario");
    if (name === "home" || name === "leftovers" || name === "recoveries") {
      setScreen("home");
      return;
    }
    if (name === "batch") {
      setScreen("batch");
      return;
    }
    // 画面確認用シナリオは編集画面へ。既定起動はホーム。
    if (name) setScreen("editor");
  }, []);

  const askUnsaved = () =>
    new Promise<UnsavedDecision>((resolve) => {
      setUnsavedResolver(() => resolve);
    });

  const askPrompt = (kind: Exclude<PromptKind, null>) =>
    new Promise<string | null>((resolve) => {
      setPrompt(kind);
      setPromptResolver(() => resolve);
    });

  /** パスを選ぶ: 本番は OS のダイアログ、Mock・試験の設定では入力欄。複数は改行でつなぐ。 */
  const askPath = async (
    kind: keyof typeof PATH_KINDS,
    suggested?: string,
  ): Promise<string | null> => {
    const picked = await backend.choosePaths?.(PATH_KINDS[kind], suggested);
    if (picked === undefined) return askPrompt({ type: kind, suggested });
    return picked ? picked.join("\n") : null;
  };

  /** 書き出し先: 本番は OS の保存ダイアログ、Mock・試験の設定ではアプリの選択ウィンドウ。 */
  const askExportPath = async (
    suggested: string,
    filter: { label: string; extensions: readonly string[] },
  ): Promise<string | null> => {
    const picked = await backend.choosePaths?.("exportFile", suggested);
    if (picked === undefined) return askPrompt({ type: "exportFile", suggested, filter });
    return picked?.[0] ?? null;
  };

  const runGuarded = (
    command:
      | { type: "NewProject" }
      | { type: "OpenProject"; path: string }
      | { type: "CloseProject" }
      | { type: "RestoreRevision"; revisionId: string }
      | { type: "RestoreBackup"; backupId: string }
      | { type: "RecoverLeftover"; leftoverId: string }
      | { type: "ApplyRecovery"; recoveryId: string },
  ) =>
    runWithUnsavedConfirm(
      command,
      // 断られた理由は編集画面では状態バーに出る。ほかの画面には出る所がないので知らせる。
      screen === "editor" ? session.run : runReported,
      askUnsaved,
    );

  /** 名前を付けて保存の初期のファイル名。 */
  const suggestedName = () => {
    const name = session.project?.name ?? tr("common.untitled");
    return name.endsWith(".vdoc")
      ? name
      : `${name.replace(/\.[^.]+$/, "")}.vdoc`;
  };

  const [trimConfirm, setTrimConfirm] = useState<{
    purpose: TrimSavePurpose;
    resolve: (ok: boolean) => void;
  } | null>(null);
  const trimWaiters = useRef<
    { before: StatusView | null; resolve: (saved: boolean) => void }[]
  >([]);
  const trimmed = Boolean(session.document?.trim);
  const settleTrimWaiters = useRef(() => {});
  settleTrimWaiters.current = () => {
    trimWaiters.current = trimWaiters.current.filter(({ before, resolve }) => {
      const saved = trimSaveResult(trimmed, session.status, before);
      if (saved !== null) resolve(saved);
      return saved === null;
    });
  };
  useEffect(() => settleTrimWaiters.current(), [trimmed, session.status]);
  // 終了の確認で「保存して終了」を出す: 保存していない変更がある（保存中・録音中も含む）。
  const saveStateNow = session.status?.save.state;
  const canSaveBeforeClose =
    !session.project?.readOnly &&
    (saveStateNow === "dirty" ||
      saveStateNow === "failed" ||
      saveStateNow === "saving" ||
      recordingActive(session.status?.recording.state ?? "idle"));
  const runSave = () =>
    runSaveFlow({
      runSave: () => session.run({ type: "Save" }),
      askPath: () => askPath("saveAs", suggestedName()),
      runSaveAs: (path) => session.run({ type: "SaveAs", path }),
    });
  /** 切り取った音声があれば、保存すると戻せないことを確かめる。 */
  const confirmTrim = (purpose: TrimSavePurpose) =>
    session.document?.trim
      ? new Promise<boolean>((resolve) => {
          // 前の確認が残っていたら、やめたものとして終わらせる。
          trimConfirm?.resolve(false);
          setTrimConfirm({ purpose, resolve });
        })
      : Promise.resolve(true);
  const onSave = () =>
    void confirmTrim("save").then((ok) => {
      if (ok) void runSave();
    });

  const onSaveAs = () =>
    void chooseSaveAsPath({
      currentPath: session.project?.path,
      confirmTrim,
      askPath: () => askPath("saveAs", suggestedName()),
    }).then((path) => {
      if (path) void session.run({ type: "SaveAs", path });
    });
  const settleTrim = async () => {
    if (!session.document?.trim) return true;
    if (!(await confirmTrim("continue"))) return false;
    const before = closeState.current.status;
    const saved = await runSave();
    if (saved.status === "rejected") return false;
    // 切り取った後の文書が届くか、保存に失敗するまで待つ。
    return new Promise<boolean>((resolve) => {
      trimWaiters.current.push({ before, resolve });
      settleTrimWaiters.current();
    });
  };

  const openProject = () => {
    void askPath("open").then((path) => {
      if (!path) return;
      void runGuarded({ type: "OpenProject", path }).then((result) => {
        if (result.status === "accepted") setScreen("editor");
      });
    });
  };

  // エクスプローラーで .vdoc を開いた（起動時・起動中）: 通常の「開く」と同じく未保存を確かめて開く。
  // 一度に開けるのは 1 件なので、複数なら最後のもの。
  const openPathRef = useRef<(path: string) => void>(() => {});
  openPathRef.current = (path: string) => {
    afterDrafts(() => {
      void runGuarded({ type: "OpenProject", path }).then((result) => {
        if (result.status === "accepted") setScreen("editor");
      });
    });
  };
  useEffect(() => {
    const take = backend.takeLaunchFiles;
    if (!take) return undefined;
    const openPending = () => {
      void take()
        .then((paths) => {
          const last = paths.at(-1);
          if (last) openPathRef.current(last);
        })
        .catch(() => undefined);
    };
    // 知らせの登録が済んでから溜まった分を取る（登録の前に届いた知らせを取りこぼさない, REV5-003）。
    if (backend.onOpenFiles) return backend.onOpenFiles(openPending);
    openPending();
    return undefined;
  }, [backend]);

  const openLibraries = (tab: LibraryTab, from: Screen) => {
    setReturnScreen(from);
    setLibraryTab(tab);
    setScreen("libraries");
  };

  // ホームの新規プロジェクト: 音声を検査 → 題名・出力先を確認 → 取り込む（UX-08、旧 APP-09）。
  const [importPaths, setImportPaths] = useState<string[]>([]);
  const [importBatch, setImportBatch] = useState(false);
  const [importTitle, setImportTitle] = useState("");
  const [importPath, setImportPath] = useState<string | null>(null);
  const [importSavePath, setImportSavePath] = useState<string | null>(null);
  const [importSaveFallback, setImportSaveFallback] = useState(false);
  const [importing, setImporting] = useState(false);
  const importInspection =
    importPath && session.audioInspection?.path === importPath
      ? session.audioInspection
      : null;

  const clearImport = () => {
    setImportPaths([]);
    setImportBatch(false);
    setImportTitle("");
    setImportPath(null);
    setImportSavePath(null);
    setImportSaveFallback(false);
  };

  const fileNameOf = (path: string) => path.split(/[/\\]/).pop() || tr("common.untitled");

  const placeFor = async (path: string) => {
    const folder = resolveImportFolder(path, true, "").folder;
    const canWrite = backend.directoryWritable
      ? await backend.directoryWritable(folder)
      : !folder.toLowerCase().includes("nowrite");
    const temp = backend.tempDir
      ? await backend.tempDir()
      : "C:/Users/mock/AppData/Local/Temp/desktop-asr";
    return resolveImportFolder(path, canWrite, temp);
  };

  /** 選んだ・落としたファイルを確認に出す。1 件ならファイルから作成、複数（か `batch`）ならバッチ。 */
  const acceptSerial = useRef(0);
  const acceptMedia = async (paths: string[], batch = false) => {
    const first = paths[0];
    if (!first) return;
    // 題名と保存先の確認はホームに出す（編集画面のカード・落としたファイルから来ることもある）。
    setScreen("home");
    acceptSerial.current += 1;
    const serial = acceptSerial.current;
    const place = await placeFor(first);
    // 調べている間に別のファイルを選んだ・落としたら、後のほうを出す。
    if (serial !== acceptSerial.current) return;
    setImportSaveFallback(place.fallback);
    setImportPaths(paths);
    setImportTitle("");
    const many = batch || paths.length > 1;
    setImportBatch(many);
    if (!many) {
      setImportPath(first);
      setImportSavePath(
        joinPath(place.folder, suggestedProjectName(fileNameOf(first))),
      );
      void session.run({ type: "InspectAudio", path: first });
      return;
    }
    setImportPath(null);
    setImportSavePath(place.folder);
  };

  const chooseMedia = (kind: MediaKind) => {
    const prompt =
      kind === "audio" ? "import" : kind === "video" ? "importVideo" : kind === "media" ? "importMedia" : "batchPaths";
    void (async () => {
      const picked = await backend.choosePaths?.(PATH_KINDS[prompt]);
      // OS のダイアログの答えは、そのまま使う（「,」「;」を含むファイル名を分けない）。
      const typed = picked === undefined ? await askPrompt({ type: prompt }) : null;
      const paths = picked ?? (typed ?? "").split(/[\n,;]/).map((item) => item.trim()).filter(Boolean);
      await acceptMedia(paths, kind === "batch");
    })();
  };

  const startRecording = () => {
    void runGuarded({ type: "NewProject" }).then(async (result) => {
      if (result.status !== "accepted") return;
      await session.run({ type: "StartRecording" });
      setScreen("editor");
    });
  };

  // ホームか空の文書にファイルを落とすと、その音声の検査を始める（本番は Tauri のドロップ）。
  const emptyDocument =
    session.document !== null &&
    !session.document.audio &&
    session.document.segments.length === 0 &&
    !session.project?.readOnly;
  const acceptMediaRef = useRef(acceptMedia);
  acceptMediaRef.current = acceptMedia;
  useEffect(() => {
    const accepts =
      screen === "home" ||
      (screen === "editor" && emptyDocument && !recordingActive(recordingState));
    if (!accepts || !backend.onFileDrop) return undefined;
    return backend.onFileDrop((paths) => {
      if (paths.length > 0) void acceptMediaRef.current(paths);
    });
  }, [backend, screen, emptyDocument, recordingState]);

  /** 同名のファイルがあるときの上書き確認（OS のダイアログは自分で確かめる）。 */
  const [overwritePath, setOverwritePath] = useState<string | null>(null);
  const chooseImportSave = async () => {
    if (importBatch) {
      const folder = await askPath("batchOutput");
      if (!folder) return;
      setImportSaveFallback(false);
      setImportSavePath(folder);
      return;
    }
    const name = importInspection?.fileName ?? tr("common.untitled");
    const picked = await backend.choosePaths?.(
      PATH_KINDS.saveAs,
      suggestedProjectName(name),
    );
    const path =
      picked === undefined
        ? await askPrompt({ type: "saveAs", suggested: suggestedProjectName(name) })
        : (picked?.join("\n") ?? null);
    if (!path) return;
    if (picked === undefined && (await backend.pathExists?.(path))) {
      setOverwritePath(path);
      return;
    }
    setImportSaveFallback(false);
    setImportSavePath(path);
  };

  const runImport = async () => {
    if (importBatch) {
      if (!importSavePath) return;
      setImporting(true);
      try {
        const result = await session.run({
          type: "EnqueueBatch",
          paths: importPaths,
          outputDir: importSavePath,
        });
        if (result.status !== "accepted") return;
        clearImport();
        setReturnScreen("home");
        setScreen("batch");
      } finally {
        setImporting(false);
      }
      return;
    }
    if (!importPath) return;
    setImporting(true);
    try {
      const result = await session.run({
        type: "ImportAudio",
        path: importPath,
      });
      if (result.status !== "accepted") return;
      // 題名はプロジェクト情報へ（保存の前に入れて、最初の保存から .vdoc に残す）。
      const title = importTitle.trim();
      if (title) {
        await session.run({
          type: "SetProjectMetadata",
          metadata: { ...emptyMetadata(), title },
        });
      }
      const before = closeState.current.status;
      const saved =
        importSavePath && (await session.run({ type: "SaveAs", path: importSavePath }));
      clearImport();
      setScreen("editor");
      if (!saved || saved.status !== "accepted") return;
      // 保存が済んだら、すぐに文字起こしを始める（保存中は始められない）。始められなければ、
      // 本文のカードに理由とボタンが残る。
      const done = await waitForStatus(saveSettled(before));
      if (done.save.state !== "failed") await session.run({ type: "StartRecognition" });
    } finally {
      setImporting(false);
    }
  };

  const hasProject =
    Boolean(session.project?.path) ||
    Boolean(session.project && session.project.name !== tr("common.untitled"));
  const editingFile =
    hasProject ||
    Boolean(
      session.document &&
        (session.document.audio || session.document.segments.length > 0),
    );

  /** APP-08〜14 共通の左ナビ。補助画面どうしは同じ戻り先を引き継ぐ。 */
  const workspaceNav: WorkspaceNavHandlers = {
    onHome: () => setScreen("home"),
    onBatch: () => {
      if (screen === "home" || screen === "editor") setReturnScreen(screen);
      setScreen("batch");
    },
    onLibrary: (tab) => {
      setLibraryTab(tab);
      if (screen === "home" || screen === "editor") setReturnScreen(screen);
      setScreen("libraries");
    },
    onBack: editingFile ? () => setScreen("editor") : undefined,
    editingName: session.project?.name ?? tr("common.untitled"),
    fileProgress: session.fileProgress,
    reservation: reservationChip,
  };

  const newProject = () => {
    void runGuarded({ type: "NewProject" }).then((result) => {
      if (result.status !== "accepted") return;
      setScreen("editor");
      setProjectInfoRequest((n) => n + 1);
    });
  };
  const importMedia = (kind: MediaKind) => {
    setScreen("home");
    chooseMedia(kind);
  };
  /** どの画面でも効く操作。編集画面からは、打っている途中の文字を先に文書へ入れる。 */
  const runAppCommand = (action: AppAction) => {
    switch (action) {
      case "home":
        return afterDrafts(() => setScreen("home"));
      case "backToEditor":
        if (editingFile) setScreen("editor");
        return;
      case "openProject":
        return afterDrafts(openProject);
      case "newProject":
        return afterDrafts(newProject);
      case "newRecording":
        if (!recordingActive(recordingState)) afterDrafts(startRecording);
        return;
      case "reserveRecording":
        if (canReserve) setReserveOpen(true);
        return;
      case "importAudio":
        return afterDrafts(() => importMedia("audio"));
      case "importVideo":
        return afterDrafts(() => importMedia("video"));
      case "importBatch":
        return afterDrafts(() => importMedia("batch"));
      case "openBatch":
        return afterDrafts(workspaceNav.onBatch);
      case "openVoiceprints":
        return afterDrafts(() => workspaceNav.onLibrary("voiceprints"));
      case "openDictionaries":
        return afterDrafts(() => workspaceNav.onLibrary("dictionaries"));
      case "openSettings":
        return workspaceNav.onLibrary("settings");
      case "toggleTheme":
        return toggleThemeMode();
    }
  };
  appCommandRef.current = runAppCommand;

  const returnToEditor =
    hasProject || returnScreen === "editor"
      ? () => setScreen("editor")
      : undefined;

  const versionNote =
    session.coreVersion && session.coreVersion !== CONTRACT_VERSION
      ? tr("appShell.versionNote", { contractVersion: CONTRACT_VERSION, coreVersion: session.coreVersion })
      : "";

  const noticeHandlers: NoticeHandlers = {
    onDismiss: session.dismissNotice,
    onAction: (action, notice) => {
      session.dismissNotice(notice.id);
      if (action === "saveAs") afterDrafts(onSaveAs);
      else if (action === "openSettings") afterDrafts(() => openLibraries("settings", screen));
      else {
        if (session.document) setScreen("editor");
        setAsrSettingsRequest((n) => n + 1);
      }
    },
    onAcceptTerm: (notice) =>
      acceptTermSuggestion(notice, session.dictionaries, session.run, session.dismissNotice),
  };

  return (
    <WindowFrameContext.Provider value={backend.windowFrame ?? null}>
    <ShortcutBindingsContext.Provider value={bindings}>
      {screen === "home" && (
        <HomeScreen
          project={session.project}
          backups={session.backups}
          leftovers={session.leftovers}
          recoveries={session.recoveries}
          recentProjects={session.recentProjects}
          startup={startupPhase(session.status)}
          projectSearch={session.projectSearch}
          onCommand={async (command) => {
            if (
              command.type === "RestoreRevision" ||
              command.type === "RestoreBackup"
            ) {
              const result = await runGuarded(command);
              if (result.status === "accepted") setScreen("editor");
              return result;
            }
            return runReported(command);
          }}
          newProject={{
            pending:
              importPaths.length > 0
                ? {
                    paths: importPaths,
                    batch: importBatch,
                    inspection: importInspection,
                    savePath: importSavePath,
                    saveFallback: importSaveFallback,
                    busy: importing,
                    title: importTitle,
                  }
                : null,
            onStartRecording: startRecording,
            ...(canReserve
              ? {
                  reservation: {
                    when:
                      reservation && !reservation.started
                        ? describeReservation(reservation, Date.now())
                        : null,
                    onOpen: () => setReserveOpen(true),
                  },
                }
              : {}),
            onChooseMedia: chooseMedia,
            onDropPaths: (paths) => {
              if (paths.length > 0) void acceptMedia(paths);
            },
            nativeDrop: Boolean(backend.onFileDrop),
            onTitleChange: setImportTitle,
            onChooseSave: () => void chooseImportSave(),
            onImport: () => void runImport(),
            onCancel: clearImport,
            inputDevices: session.inputDevices,
            backend,
          }}
          editing={
            editingFile
              ? { name: session.project?.name ?? tr("common.untitled"), dirty: Boolean(session.project?.dirty) }
              : null
          }
          onResumeEditing={() => setScreen("editor")}
          onOpenProject={openProject}
          onOpenRecent={(path) => {
            void runGuarded({ type: "OpenProject", path }).then((result) => {
              if (result.status === "accepted") setScreen("editor");
            });
          }}
          onRecoverLeftover={(leftoverId) => {
            void runGuarded({ type: "RecoverLeftover", leftoverId }).then(
              (result) => {
                if (result.status === "accepted") setScreen("editor");
              },
            );
          }}
          onApplyRecovery={(recoveryId) => {
            void runGuarded({ type: "ApplyRecovery", recoveryId }).then(
              (result) => {
                if (result.status === "accepted") setScreen("editor");
              },
            );
          }}
          nav={workspaceNav}
        />
      )}

      {screen === "editor" && (
        <MainEditor
          backend={backend}
          session={session}
          versionNote={versionNote}
          onSave={() => afterDrafts(onSave)}
          commitDraftsRef={commitDraftsRef}
          noticeBadge={<NoticeBadge notices={session.notices} {...noticeHandlers} />}
          onSaveAs={() => afterDrafts(onSaveAs)}
          onGoHome={() => afterDrafts(() => setScreen("home"))}
          onOpenLibraries={(tab) => afterDrafts(() => openLibraries(tab, "editor"))}
          askPath={(kind) => askPath(kind)}
          askExportPath={askExportPath}
          leftovers={session.leftovers}
          recoveries={session.recoveries}
          asrSettingsRequest={asrSettingsRequest}
          projectInfoRequest={projectInfoRequest}
          onStartRecording={() => afterDrafts(startRecording)}
          onReserve={canReserve ? () => setReserveOpen(true) : undefined}
          reservationChip={reservationChip}
          onImportMedia={() => afterDrafts(() => chooseMedia("media"))}
          onAppCommand={runAppCommand}
          settleTrim={settleTrim}
        />
      )}

      {screen === "libraries" && (
        <LibrariesScreen
          projectName={session.project?.name ?? null}
          tab={libraryTab}
          voiceprints={session.voiceprints}
          dictionaries={session.dictionaries}
          dictionaryTerms={session.dictionaryTerms}
          asrSettings={session.asrSettings}
          activationBlocked={
            hasProject || session.document
              ? null
              : tr("appShell.activationBlocked")
          }
          features={session.features}
          appDbBackups={session.appDbBackups}
          inputDevices={session.inputDevices}
          onCommand={runReported}
          nav={workspaceNav}
          onReturnToEditor={returnToEditor}
          askPath={(kind) => askPath(kind)}
          askPassphrase={(purpose) => askPrompt({ type: "passphrase", purpose })}
          backend={backend}
          status={session.status}
          keyBindings={session.keyBindings}
          backups={session.backups}
          askExportPath={askExportPath}
          notify={session.notify}
        />
      )}

      {screen === "batch" && (
        <BatchScreen
          batch={session.batch}
          onCommand={runReported}
          nav={workspaceNav}
          askEnqueue={async () => {
            const pathsRaw = await askPath("batchPaths");
            if (!pathsRaw) return null;
            const outputDir = await askPath("batchOutput");
            if (!outputDir) return null;
            const paths = pathsRaw
              .split(/[\n,;]/)
              .map((p) => p.trim())
              .filter(Boolean);
            if (paths.length === 0) return null;
            return { paths, outputDir };
          }}
          askRelocate={() => askPath("relocate")}
        />
      )}

      <NoticeStack
        notices={session.notices}
        onFade={session.fadeNotice}
        {...noticeHandlers}
      />
      {screen !== "editor" && (
        <NoticeBadge notices={session.notices} standalone {...noticeHandlers} />
      )}

      {reserveOpen && (
        <ReservationDialog
          reservation={reservation?.started ? null : reservation}
          inputDevices={session.inputDevices}
          backend={backend}
          onCommand={runReported}
          onReserve={reserve}
          onClose={() => setReserveOpen(false)}
        />
      )}

      {overwritePath && (
        <ConfirmDialog
          title={tr("appShell.title")}
          body={tr("appShell.body", { overwritePath })}
          confirmLabel={tr("appShell.confirmLabel")}
          onCancel={() => setOverwritePath(null)}
          onConfirm={() => {
            setImportSavePath(overwritePath);
            setOverwritePath(null);
          }}
        />
      )}

      {closeReasons && (
        <ConfirmDialog
          title={tr("appShell.title2")}
          body={
            closeBusy
              ? tr("appShell.body2")
              : [
                  ...closeReasons,
                  ...(trimmed && canSaveBeforeClose
                    ? [tr("appShell.body3")]
                    : []),
                  ...(closeError ? [closeError] : []),
                ].join("\n")
          }
          confirmLabel={canSaveBeforeClose ? tr("appShell.confirmLabel2") : tr("common.finish")}
          confirmDisabled={closeBusy}
          secondaryLabel={canSaveBeforeClose && !closeBusy ? tr("appShell.secondaryLabel") : undefined}
          onSecondary={() => {
            setCloseReasons(null);
            void backend.confirmClose?.();
          }}
          onCancel={() => {
            if (closeBusy) return;
            setCloseReasons(null);
            setCloseError(null);
          }}
          onConfirm={() => {
            if (!canSaveBeforeClose) {
              setCloseReasons(null);
              void backend.confirmClose?.();
              return;
            }
            setCloseBusy(true);
            setCloseError(null);
            void saveThenClose({
              status: () => closeState.current.status,
              waitFor: waitForStatus,
              run: session.run,
              save: runSave,
            }).then((result) => {
              setCloseBusy(false);
              if (result.ok) {
                setCloseReasons(null);
                void backend.confirmClose?.();
              } else if (result.message) {
                setCloseError(result.message);
              }
            });
          }}
        />
      )}

      {trimConfirm && session.document && (
        <TrimSaveDialog
          document={session.document}
          purpose={trimConfirm.purpose}
          onClose={(ok) => {
            setTrimConfirm(null);
            trimConfirm.resolve(ok);
          }}
        />
      )}

      {unsavedResolver && (
        <ConfirmDialog
          title={tr("appShell.title3")}
          body={
            tr("appShell.body4")
          }
          confirmLabel={tr("appShell.confirmLabel3")}
          onCancel={() => {
            unsavedResolver("cancel");
            setUnsavedResolver(null);
          }}
          onConfirm={() => {
            unsavedResolver("discard");
            setUnsavedResolver(null);
          }}
        />
      )}

      {prompt && promptResolver && prompt.type === "passphrase" && (
        <PromptDialog
          title={tr("appShell.title4")}
          body={
            prompt.purpose === "restore"
              ? tr("appShell.body5")
              : tr("appShell.body6", { min: PASSPHRASE_MIN })
          }
          label={tr("appShell.label")}
          allowEmpty
          initialValue=""
          confirmLabel={prompt.purpose === "restore" ? tr("common.restore") : tr("common.backup")}
          onCancel={() => {
            promptResolver(null);
            setPromptResolver(null);
            setPrompt(null);
          }}
          onConfirm={(value) => {
            promptResolver(value);
            setPromptResolver(null);
            setPrompt(null);
          }}
        />
      )}
      {prompt && promptResolver && prompt.type !== "passphrase" && (
        <FilePickerDialog
          {...PICKER_META[prompt.type]}
          filter={prompt.filter !== undefined ? prompt.filter : PICKER_META[prompt.type].filter}
          initialPath={pickerInitialPath(prompt.type, prompt.suggested)}
          backend={backend}
          onCancel={() => {
            promptResolver(null);
            setPromptResolver(null);
            setPrompt(null);
          }}
          onConfirm={(value) => {
            promptResolver(value);
            setPromptResolver(null);
            setPrompt(null);
          }}
        />
      )}
    </ShortcutBindingsContext.Provider>
    </WindowFrameContext.Provider>
  );
}
