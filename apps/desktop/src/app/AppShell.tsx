import { CONTRACT_VERSION } from "@desktop-asr/contract";
import { useEffect, useRef, useState } from "react";
import type { Backend, PathKind } from "../backend/index.ts";
import { BatchScreen } from "../components/BatchScreen.tsx";
import { ConfirmDialog } from "../components/ConfirmDialog.tsx";
import { HomeScreen } from "../components/HomeScreen.tsx";
import { ImportScreen } from "../components/ImportScreen.tsx";
import {
  LibrariesScreen,
  type LibraryTab,
} from "../components/LibrariesScreen.tsx";
import { NoticeStack } from "../components/NoticeStack.tsx";
import { PromptDialog } from "../components/PromptDialog.tsx";
import type { WorkspaceNavHandlers } from "../components/WorkspaceShell.tsx";
import { joinPath, resolveImportFolder, suggestedProjectName } from "./importFlow.ts";
import { MainEditor } from "./MainEditor.tsx";
import { runSaveFlow } from "./saveFlow.ts";
import { runWithUnsavedConfirm, type UnsavedDecision } from "./unsavedFlow.ts";
import { useDocumentSession } from "./useDocumentSession.ts";

export interface AppShellProps {
  backend: Backend;
  initialScreen?: "home" | "editor" | "libraries" | "batch" | "import";
}

type PromptKind =
  | { type: "open" }
  | { type: "import" }
  | { type: "importVideo" }
  | { type: "saveAs" }
  | { type: "exportSettings" }
  | { type: "importSettings" }
  | { type: "passphrase" }
  | { type: "batchPaths" }
  | { type: "batchOutput" }
  | { type: "relocate" }
  | null;

type Screen = "home" | "editor" | "libraries" | "batch" | "import";

/** 入力欄の種類 → OS のダイアログの種類。 */
const PATH_KINDS = {
  open: "openProject",
  import: "importAudio",
  importVideo: "importVideo",
  saveAs: "saveProject",
  exportSettings: "exportSettings",
  importSettings: "importSettings",
  batchPaths: "batchAudio",
  batchOutput: "batchOutput",
  relocate: "relocateAudio",
} as const satisfies Record<string, PathKind>;

/**
 * ホーム / 編集 / ライブラリを切り替えるアプリ殻。
 */
export function AppShell({ backend, initialScreen = "home" }: AppShellProps) {
  const session = useDocumentSession(backend);
  const [screen, setScreen] = useState<Screen>(initialScreen);
  const [asrSettingsRequest, setAsrSettingsRequest] = useState(0);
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
    if (picked === undefined) return askPrompt({ type: kind });
    return picked ? picked.join("\n") : null;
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
  ) => runWithUnsavedConfirm(command, session.run, askUnsaved);

  /** 名前を付けて保存の初期のファイル名。 */
  const suggestedName = () => {
    const name = session.project?.name ?? "無題";
    return name.endsWith(".vdoc")
      ? name
      : `${name.replace(/\.[^.]+$/, "")}.vdoc`;
  };

  const onSave = () =>
    void runSaveFlow({
      runSave: () => session.run({ type: "Save" }),
      askPath: () => askPath("saveAs", suggestedName()),
      runSaveAs: (path) => session.run({ type: "SaveAs", path }),
    });

  const onSaveAs = () => {
    void askPath("saveAs", suggestedName()).then((path) => {
      if (!path) return;
      void session.run({ type: "SaveAs", path });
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

  const openLibraries = (tab: LibraryTab, from: Screen) => {
    setReturnScreen(from);
    setLibraryTab(tab);
    setScreen("libraries");
  };

  // APP-09: 音声を検査 → 出力先を確認 → 取り込む（UX-08）。
  const [importPaths, setImportPaths] = useState<string[]>([]);
  const [importPath, setImportPath] = useState<string | null>(null);
  const [importSavePath, setImportSavePath] = useState<string | null>(null);
  const [importSaveFallback, setImportSaveFallback] = useState(false);
  const [importing, setImporting] = useState(false);
  const importInspection =
    importPath && session.audioInspection?.path === importPath
      ? session.audioInspection
      : null;

  const importAudio = () => {
    setImportPaths([]);
    setImportPath(null);
    setImportSavePath(null);
    setImportSaveFallback(false);
    setScreen("import");
  };

  const fileNameOf = (path: string) => path.split(/[/\\]/).pop() || "無題";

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

  const acceptMedia = async (paths: string[]) => {
    const first = paths[0];
    if (!first) return;
    const place = await placeFor(first);
    setImportSaveFallback(place.fallback);
    setImportPaths(paths);
    if (paths.length === 1) {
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

  const chooseMedia = (kind: "audio" | "video") => {
    const prompt = kind === "audio" ? "import" : "importVideo";
    void (async () => {
      const picked = await backend.choosePaths?.(PATH_KINDS[prompt]);
      const raw =
        picked === undefined
          ? await askPrompt({ type: prompt })
          : picked
            ? picked.join("\n")
            : null;
      if (!raw) return;
      const paths = raw
        .split(/[\n,;]/)
        .map((item) => item.trim())
        .filter(Boolean);
      await acceptMedia(paths);
    })();
  };

  const startRecording = () => {
    void runGuarded({ type: "NewProject" }).then(async (result) => {
      if (result.status !== "accepted") return;
      await session.run({ type: "StartRecording" });
      setScreen("editor");
    });
  };

  // 取り込み画面にファイルを落とすと、その音声の検査を始める（本番は Tauri のドロップ）。
  const acceptMediaRef = useRef(acceptMedia);
  acceptMediaRef.current = acceptMedia;
  useEffect(() => {
    if (screen !== "import" || !backend.onFileDrop) return undefined;
    return backend.onFileDrop((paths) => {
      if (paths.length > 0) void acceptMediaRef.current(paths);
    });
  }, [backend, screen]);

  /** 同名のファイルがあるときの上書き確認（OS のダイアログは自分で確かめる）。 */
  const [overwritePath, setOverwritePath] = useState<string | null>(null);
  const chooseImportSave = async () => {
    const name = importInspection?.fileName ?? "無題";
    const picked = await backend.choosePaths?.(
      PATH_KINDS.saveAs,
      suggestedProjectName(name),
    );
    const path =
      picked === undefined
        ? await askPrompt({ type: "saveAs" })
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
    if (importPaths.length > 1) {
      if (!importSavePath) return;
      setImporting(true);
      try {
        const result = await session.run({
          type: "EnqueueBatch",
          paths: importPaths,
          outputDir: importSavePath,
        });
        if (result.status !== "accepted") return;
        setImportPaths([]);
        setImportPath(null);
        setImportSavePath(null);
        setImportSaveFallback(false);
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
      if (importSavePath) {
        await session.run({ type: "SaveAs", path: importSavePath });
      }
      setImportPath(null);
      setImportSavePath(null);
      setScreen("editor");
    } finally {
      setImporting(false);
    }
  };

  const hasProject =
    Boolean(session.project?.path) ||
    Boolean(session.project && session.project.name !== "無題");
  const editingFile =
    hasProject ||
    Boolean(
      session.document &&
        (session.document.audio || session.document.segments.length > 0),
    );

  /** APP-08〜14 共通の左ナビ。補助画面どうしは同じ戻り先を引き継ぐ。 */
  const workspaceNav: WorkspaceNavHandlers = {
    onHome: () => setScreen("home"),
    onImportAudio: importAudio,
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
  };

  const returnToEditor =
    hasProject || returnScreen === "editor"
      ? () => setScreen("editor")
      : undefined;

  const versionNote =
    session.coreVersion && session.coreVersion !== CONTRACT_VERSION
      ? `（契約不一致 UI ${CONTRACT_VERSION} / コア ${session.coreVersion}）`
      : "";

  return (
    <>
      {screen === "home" && (
        <HomeScreen
          project={session.project}
          backups={session.backups}
          leftovers={session.leftovers}
          recoveries={session.recoveries}
          recentProjects={session.recentProjects}
          onCommand={async (command) => {
            if (
              command.type === "RestoreRevision" ||
              command.type === "RestoreBackup"
            ) {
              const result = await runGuarded(command);
              if (result.status === "accepted") setScreen("editor");
              return result;
            }
            return session.run(command);
          }}
          onNewProject={() => {
            void runGuarded({ type: "NewProject" }).then((result) => {
              if (result.status === "accepted") setScreen("editor");
            });
          }}
          onOpenProject={openProject}
          onOpenRecent={(path) => {
            void runGuarded({ type: "OpenProject", path }).then((result) => {
              if (result.status === "accepted") setScreen("editor");
            });
          }}
          onImportAudio={importAudio}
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
          onOpen={openProject}
          onSave={() => void onSave()}
          onSaveAs={onSaveAs}
          onGoHome={() => setScreen("home")}
          onOpenLibraries={(tab) => openLibraries(tab, "editor")}
          leftovers={session.leftovers}
          recoveries={session.recoveries}
          asrSettingsRequest={asrSettingsRequest}
        />
      )}

      {screen === "libraries" && (
        <LibrariesScreen
          tab={libraryTab}
          voiceprints={session.voiceprints}
          dictionaries={session.dictionaries}
          dictionaryTerms={session.dictionaryTerms}
          features={session.features}
          appDbBackups={session.appDbBackups}
          inputDevices={session.inputDevices}
          onCommand={session.run}
          nav={workspaceNav}
          onReturnToEditor={returnToEditor}
          askPath={(kind) => askPath(kind)}
          askPassphrase={() => askPrompt({ type: "passphrase" })}
          backend={backend}
          onOpenSetting={(target) => {
            if (target.kind === "library") setLibraryTab(target.tab);
            else if (target.kind === "home") setScreen("home");
            else if (session.document) {
              setScreen("editor");
              if (target.kind === "asrPane") {
                setAsrSettingsRequest((n) => n + 1);
              }
            }
          }}
        />
      )}

      {screen === "import" && (
        <ImportScreen
          nav={workspaceNav}
          paths={importPaths}
          path={importPath}
          inspection={importInspection}
          savePath={importSavePath}
          saveFallback={importSaveFallback}
          busy={importing}
          onStartRecording={startRecording}
          onChooseAudio={() => chooseMedia("audio")}
          onChooseVideo={() => chooseMedia("video")}
          nativeDrop={Boolean(backend.onFileDrop)}
          onDropPaths={(paths) => {
            if (paths.length > 0) void acceptMedia(paths);
          }}
          onChooseSave={() => void chooseImportSave()}
          onImport={() => void runImport()}
        />
      )}

      {screen === "batch" && (
        <BatchScreen
          batch={session.batch}
          onCommand={session.run}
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
        onDismiss={session.dismissNotice}
        onAction={(action, notice) => {
          session.dismissNotice(notice.id);
          if (action === "saveAs") onSaveAs();
          else if (action === "openSettings") openLibraries("settings", screen);
          else {
            if (session.document) setScreen("editor");
            setAsrSettingsRequest((n) => n + 1);
          }
        }}
        onAcceptTerm={(notice) => {
          const dictionaryId =
            session.dictionaries.find((d) => !d.common)?.id ??
            session.dictionaries[0]?.id;
          if (!dictionaryId || !notice.term) {
            session.dismissNotice(notice.id);
            return;
          }
          void session
            .run({
              type: "AddDictionaryTerm",
              dictionaryId,
              term: notice.term,
              alias: notice.wrong ?? null,
            })
            .then(() => session.dismissNotice(notice.id));
        }}
      />

      {overwritePath && (
        <ConfirmDialog
          title="同じ名前のファイルがあります"
          body={`${overwritePath}\n取り込んで保存すると、このファイルを上書きします。`}
          confirmLabel="上書きする"
          onCancel={() => setOverwritePath(null)}
          onConfirm={() => {
            setImportSavePath(overwritePath);
            setOverwritePath(null);
          }}
        />
      )}

      {unsavedResolver && (
        <ConfirmDialog
          title="保存していない変更があります"
          body={
            "続行すると未保存の編集内容は破棄されます。\n" +
            "先に保存する場合はキャンセルしてから保存してください。"
          }
          confirmLabel="破棄して続行"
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

      {prompt && promptResolver && (
        <PromptDialog
          title={
            prompt.type === "saveAs"
              ? "名前を付けて保存"
              : prompt.type === "open"
                ? "プロジェクトを開く"
                : prompt.type === "import"
                  ? "音声ファイルを取り込む"
                  : prompt.type === "importVideo"
                    ? "動画ファイルを取り込む"
                  : prompt.type === "exportSettings"
                    ? "設定の書き出し先"
                    : prompt.type === "importSettings"
                      ? "設定の取り込み元"
                      : prompt.type === "batchPaths"
                        ? "バッチ入力ファイル"
                        : prompt.type === "batchOutput"
                          ? "バッチ出力先"
                          : prompt.type === "relocate"
                            ? "入力ファイルの場所"
                            : "声紋バックアップのパスフレーズ"
          }
          body={
            prompt.type === "passphrase"
              ? "8 文字以上のパスフレーズを入力するか、空欄で端末鍵バックアップにします。"
              : prompt.type === "batchPaths" ||
                  prompt.type === "import" ||
                  prompt.type === "importVideo"
                ? "パスをカンマまたは改行で複数指定できます（Mock）。"
                : "パスを入力してください（Mock）。"
          }
          label={prompt.type === "passphrase" ? "パスフレーズ" : "パス"}
          allowEmpty={prompt.type === "passphrase"}
          initialValue={
            prompt.type === "saveAs"
              ? "C:/Users/mock/Documents/無題.vdoc"
              : prompt.type === "open"
                ? "C:/Users/mock/Documents/サンプル会議.vdoc"
                : prompt.type === "import"
                  ? "C:/Users/mock/Music/meeting.wav"
                  : prompt.type === "importVideo"
                    ? "C:/Users/mock/Videos/a.mp4,C:/Users/mock/Videos/b.mp4"
                  : prompt.type === "exportSettings"
                    ? "C:/Users/mock/Documents/asr-settings.json"
                    : prompt.type === "importSettings"
                      ? "C:/Users/mock/Documents/asr-settings.json"
                      : prompt.type === "batchPaths"
                        ? "C:/Users/mock/Music/a.wav,C:/Users/mock/Music/b.wav"
                        : prompt.type === "batchOutput"
                          ? "C:/Users/mock/Documents/batch-out"
                          : prompt.type === "relocate"
                            ? "C:/Users/mock/Music/relocated.wav"
                            : ""
          }
          confirmLabel={
            prompt.type === "passphrase"
              ? "バックアップ"
              : prompt.type === "saveAs"
                ? "保存"
                : prompt.type === "open"
                  ? "開く"
                  : prompt.type === "import"
                    ? "取り込む"
                    : "実行"
          }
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
    </>
  );
}
