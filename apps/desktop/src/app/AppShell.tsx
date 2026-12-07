import { CONTRACT_VERSION } from "@desktop-asr/contract";
import { useEffect, useState } from "react";
import type { Backend } from "../backend/index.ts";
import { BatchScreen } from "../components/BatchScreen.tsx";
import { ConfirmDialog } from "../components/ConfirmDialog.tsx";
import { HomeScreen } from "../components/HomeScreen.tsx";
import {
  LibrariesScreen,
  type LibraryTab,
} from "../components/LibrariesScreen.tsx";
import { NoticeStack } from "../components/NoticeStack.tsx";
import { PromptDialog } from "../components/PromptDialog.tsx";
import { MainEditor } from "./MainEditor.tsx";
import { runSaveFlow } from "./saveFlow.ts";
import {
  runWithUnsavedConfirm,
  type UnsavedDecision,
} from "./unsavedFlow.ts";
import { useDocumentSession } from "./useDocumentSession.ts";

export interface AppShellProps {
  backend: Backend;
  initialScreen?: "home" | "editor" | "libraries" | "batch";
}

type PromptKind =
  | { type: "open" }
  | { type: "import" }
  | { type: "saveAs" }
  | { type: "exportSettings" }
  | { type: "importSettings" }
  | { type: "passphrase" }
  | { type: "batchPaths" }
  | { type: "batchOutput" }
  | { type: "relocate" }
  | null;

type Screen = "home" | "editor" | "libraries" | "batch";

/**
 * ホーム / 編集 / ライブラリを切り替えるアプリ殻。
 */
export function AppShell({
  backend,
  initialScreen = "editor",
}: AppShellProps) {
  const session = useDocumentSession(backend);
  const [screen, setScreen] = useState<Screen>(initialScreen);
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
    if (
      name === "home" ||
      name === "leftovers" ||
      name === "recoveries"
    ) {
      setScreen("home");
    }
    if (name === "batch") setScreen("batch");
    if (name === "readOnly") setScreen("editor");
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

  const onSave = () =>
    void runSaveFlow({
      runSave: () => session.run({ type: "Save" }),
      askPath: () => askPrompt({ type: "saveAs" }),
      runSaveAs: (path) => session.run({ type: "SaveAs", path }),
    });

  const onSaveAs = () => {
    void askPrompt({ type: "saveAs" }).then((path) => {
      if (!path) return;
      void session.run({ type: "SaveAs", path });
    });
  };

  const openLibraries = (tab: LibraryTab, from: Screen) => {
    setReturnScreen(from);
    setLibraryTab(tab);
    setScreen("libraries");
  };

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
          appDbBackups={session.appDbBackups}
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
          onOpenProject={() => {
            void askPrompt({ type: "open" }).then((path) => {
              if (!path) return;
              void runGuarded({ type: "OpenProject", path }).then((result) => {
                if (result.status === "accepted") setScreen("editor");
              });
            });
          }}
          onImportAudio={() => {
            void askPrompt({ type: "import" }).then((path) => {
              if (!path) return;
              void session.run({ type: "ImportAudio", path }).then((result) => {
                if (result.status === "accepted") setScreen("editor");
              });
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
          onOpenEditor={() => setScreen("editor")}
          onOpenLibraries={(tab) => openLibraries(tab, "home")}
          onOpenBatch={() => {
            setReturnScreen("home");
            setScreen("batch");
          }}
        />
      )}

      {screen === "editor" && (
        <MainEditor
          backend={backend}
          session={session}
          versionNote={versionNote}
          onSave={() => void onSave()}
          onSaveAs={onSaveAs}
          onGoHome={() => setScreen("home")}
          onOpenLibraries={(tab) => openLibraries(tab, "editor")}
          leftovers={session.leftovers}
          recoveries={session.recoveries}
          onRecoverLeftover={(leftoverId) => {
            void runGuarded({ type: "RecoverLeftover", leftoverId });
          }}
          onApplyRecovery={(recoveryId) => {
            void runGuarded({ type: "ApplyRecovery", recoveryId }).then(
              (result) => {
                if (result.status === "accepted") setScreen("editor");
              },
            );
          }}
        />
      )}

      {screen === "libraries" && (
        <LibrariesScreen
          tab={libraryTab}
          onTabChange={setLibraryTab}
          voiceprints={session.voiceprints}
          dictionaries={session.dictionaries}
          dictionaryTerms={session.dictionaryTerms}
          features={session.features}
          appDbBackups={session.appDbBackups}
          onCommand={session.run}
          onBack={() => setScreen(returnScreen)}
          askPath={(kind) => askPrompt({ type: kind })}
          askPassphrase={() => askPrompt({ type: "passphrase" })}
        />
      )}

      {screen === "batch" && (
        <BatchScreen
          batch={session.batch}
          onCommand={session.run}
          onBack={() => setScreen(returnScreen)}
          askEnqueue={async () => {
            const pathsRaw = await askPrompt({ type: "batchPaths" });
            if (!pathsRaw) return null;
            const outputDir = await askPrompt({ type: "batchOutput" });
            if (!outputDir) return null;
            const paths = pathsRaw
              .split(/[\n,;]/)
              .map((p) => p.trim())
              .filter(Boolean);
            if (paths.length === 0) return null;
            return { paths, outputDir };
          }}
          askRelocate={() => askPrompt({ type: "relocate" })}
        />
      )}

      <NoticeStack
        notices={session.notices}
        onDismiss={session.dismissNotice}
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
              : prompt.type === "batchPaths"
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
