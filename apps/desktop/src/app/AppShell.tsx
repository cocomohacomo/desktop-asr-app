import { CONTRACT_VERSION } from "@desktop-asr/contract";
import { useEffect, useState } from "react";
import type { Backend } from "../backend/index.ts";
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
  initialScreen?: "home" | "editor" | "libraries";
}

type PromptKind =
  | { type: "open" }
  | { type: "import" }
  | { type: "saveAs" }
  | { type: "exportSettings" }
  | { type: "importSettings" }
  | { type: "passphrase" }
  | null;

type Screen = "home" | "editor" | "libraries";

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
    if (name === "home" || name === "leftovers") setScreen("home");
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
      | { type: "RecoverLeftover"; leftoverId: string },
  ) => runWithUnsavedConfirm(command, session.run, askUnsaved);

  const onSave = () =>
    void runSaveFlow({
      runSave: () => session.run({ type: "Save" }),
      askPath: () => askPrompt({ type: "saveAs" }),
      runSaveAs: (path) => session.run({ type: "SaveAs", path }),
    });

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
          onOpenEditor={() => setScreen("editor")}
          onOpenLibraries={(tab) => openLibraries(tab, "home")}
        />
      )}

      {screen === "editor" && (
        <MainEditor
          backend={backend}
          session={session}
          versionNote={versionNote}
          onSave={() => void onSave()}
          onGoHome={() => setScreen("home")}
          onOpenLibraries={(tab) => openLibraries(tab, "editor")}
          leftovers={session.leftovers}
          onRecoverLeftover={(leftoverId) => {
            void runGuarded({ type: "RecoverLeftover", leftoverId });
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

      <NoticeStack
        notices={session.notices}
        onDismiss={session.dismissNotice}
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
                      : "声紋バックアップのパスフレーズ"
          }
          body={
            prompt.type === "passphrase"
              ? "8 文字以上のパスフレーズを入力するか、空欄で端末鍵バックアップにします。"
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
