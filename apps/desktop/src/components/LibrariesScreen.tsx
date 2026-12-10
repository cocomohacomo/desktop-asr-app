import type {
  CommandResult,
  AppDbBackupsView,
  Command,
  DictionaryTerm,
  DictionaryView,
  FeatureEntry,
  VoiceprintLibraryView,
} from "@desktop-asr/contract";
import { useEffect, useState } from "react";
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import styles from "./LibrariesScreen.module.css";
import {
  WorkspaceShell,
  type WorkspaceNavHandlers,
} from "./WorkspaceShell.tsx";

export type LibraryTab = "voiceprints" | "dictionaries" | "settings";

/** APP-12〜14 のページ見出し（範囲・題・説明）。 */
function voiceprintStateLabel(
  state: VoiceprintLibraryView["state"] | undefined,
): string {
  if (!state) return "未確認";
  switch (state.kind) {
    case "ready":
      return "利用可能";
    case "loading":
      return "読み込み中";
    case "unavailable":
      return "利用不可: " + state.reason;
    case "accessDenied":
      return "アクセスできません: " + state.reason;
  }
}

function featureStateLabel(entry: FeatureEntry | undefined): string {
  if (!entry) return "未確認";
  switch (entry.state.kind) {
    case "available":
      return "利用可能";
    case "experimental":
      return "試験的";
    case "modelDependent":
      return "モデル依存";
    case "unverified":
      return "未検証";
    case "unavailable":
      return "利用不可: " + entry.state.reason;
  }
}

const PAGE: Record<
  LibraryTab,
  { scope: string; title: string; description: string }
> = {
  voiceprints: {
    scope: "アプリ共通ライブラリ",
    title: "話者ライブラリ",
    description:
      "話者割当はプロジェクト、声紋本体は ASR ライブラリの暗号化声紋ストア（この PC）で管理します。",
  },
  dictionaries: {
    scope: "アプリ共通ライブラリ",
    title: "辞書ライブラリ",
    description: "共通辞書と追加辞書の語句を管理します。",
  },
  settings: {
    scope: "アプリ共通設定",
    title: "設定",
    description:
      "この PC のアプリ共通設定を管理します。プロジェクト単位の認識条件は、編集画面の ASR 設定で変更します。",
  },
};

export interface LibrariesScreenProps {
  tab: LibraryTab;
  voiceprints: VoiceprintLibraryView | null;
  dictionaries: DictionaryView[];
  dictionaryTerms: { dictionaryId: string; terms: DictionaryTerm[] } | null;
  features: FeatureEntry[];
  appDbBackups: AppDbBackupsView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
  nav: WorkspaceNavHandlers;
  /** プロジェクトが開いているとき、編集画面へ戻る。 */
  onReturnToEditor?: () => void;
  askPath: (kind: "exportSettings" | "importSettings") => Promise<string | null>;
  askPassphrase: () => Promise<string | null>;
}

/** APP-12 / APP-13 / APP-14 補助画面。 */
export function LibrariesScreen({
  tab,
  voiceprints,
  dictionaries,
  dictionaryTerms,
  features,
  appDbBackups,
  onCommand,
  nav,
  onReturnToEditor,
  askPath,
  askPassphrase,
}: LibrariesScreenProps) {
  const [selectedDict, setSelectedDict] = useState(
    dictionaries.find((d) => !d.common)?.id ?? dictionaries[0]?.id ?? "",
  );
  const [termDraft, setTermDraft] = useState("");
  const [termQuery, setTermQuery] = useState("");
  const [termError, setTermError] = useState<string | null>(null);
  const [pendingDeleteTerm, setPendingDeleteTerm] = useState<string | null>(null);
  const [bulkDraft, setBulkDraft] = useState("");

  useEffect(() => {
    if (!selectedDict && dictionaries[0]) {
      setSelectedDict(dictionaries[0].id);
    }
  }, [dictionaries, selectedDict]);

  useEffect(() => {
    if (tab === "dictionaries" && selectedDict) {
      void onCommand({
        type: "RequestDictionaryTerms",
        dictionaryId: selectedDict,
      });
    }
  }, [tab, selectedDict, onCommand]);

  const terms =
    dictionaryTerms?.dictionaryId === selectedDict
      ? dictionaryTerms.terms
      : [];

  const updateDictionaryTerms = async (next: DictionaryTerm[]) => {
    const result = await onCommand({
      type: "SetDictionaryTerms",
      dictionaryId: selectedDict,
      terms: next,
    });
    if (result.status === "rejected") {
      setTermError(result.message);
      return false;
    }
    setTermError(null);
    return true;
  };

  const editTerm = async (term: DictionaryTerm) => {
    const nextText = window.prompt("用語", term.term);
    if (nextText === null || !nextText.trim()) return;
    const next = terms.map((item) =>
      item.term === term.term
        ? { ...item, term: nextText.trim() }
        : item,
    );
    await updateDictionaryTerms(next);
  };

  const deletePendingTerm = async () => {
    if (pendingDeleteTerm === null) return;
    const next = terms.filter((term) => term.term !== pendingDeleteTerm);
    if (await updateDictionaryTerms(next)) setPendingDeleteTerm(null);
  };

  const filteredTerms = terms.filter((term) => {
    const query = termQuery.trim().toLocaleLowerCase();
    if (!query) return true;
    return [
      term.term,
      term.reading ?? "",
      ...term.aliases,
    ].some((value) => value.toLocaleLowerCase().includes(query));
  });

  return (
    <WorkspaceShell
      active={tab}
      nav={nav}
      scope={PAGE[tab].scope}
      title={PAGE[tab].title}
      description={PAGE[tab].description}
      actions={
        onReturnToEditor && (
          <Button onClick={onReturnToEditor}>編集画面に戻る</Button>
        )
      }
    >

      {tab === "voiceprints" && (
        <section className={styles.panel} aria-label="話者ライブラリ">
          <div className={styles.toolbar}>
            <Button
              disabled={voiceprints?.working}
              onClick={() => void onCommand({ type: "RefreshVoiceprints" })}
            >
              再読込
            </Button>
            <span className={styles.meta}>
              登録は編集画面で発話を選択し、試聴・確認してから行います。
            </span>
            <Button
              onClick={() => {
                void askPassphrase().then((passphrase) => {
                  if (passphrase === null) return;
                  void onCommand({
                    type: "BackupVoiceprints",
                    passphrase: passphrase || null,
                  });
                });
              }}
            >
              声紋バックアップ
            </Button>
          </div>
          <p className={styles.meta}>
            状態: {voiceprintStateLabel(voiceprints?.state)}
            {voiceprints?.working ? " · 更新中" : ""}
            {" · "}
            声紋機能:{" "}
            {featureStateLabel(features.find((f) => f.key === "voiceprint"))}
          </p>
          <ul className={styles.list}>
            {(voiceprints?.profiles ?? []).map((profile) => (
              <li key={profile.id} className={styles.row}>
                <div>
                  <div className={styles.name}>{profile.displayName}</div>
                  <div className={styles.meta}>
                    {profile.samples} サンプル / {profile.seconds} 秒 ·{" "}
                    {profile.active ? "識別オン" : "識別オフ"}
                  </div>
                </div>
                <div className={styles.actions}>
                  <Button
                    onClick={() =>
                      void onCommand({
                        type: "SetVoiceprintActive",
                        profileId: profile.id,
                        active: !profile.active,
                      })
                    }
                  >
                    {profile.active ? "オフ" : "オン"}
                  </Button>
                  <Button
                    onClick={() => {
                      const name = window.prompt(
                        "表示名",
                        profile.displayName,
                      );
                      if (!name) return;
                      void onCommand({
                        type: "RenameVoiceprint",
                        profileId: profile.id,
                        displayName: name,
                      });
                    }}
                  >
                    改名
                  </Button>
                  <Button
                    onClick={() =>
                      void onCommand({
                        type: "DeleteVoiceprint",
                        profileId: profile.id,
                      })
                    }
                  >
                    削除
                  </Button>
                </div>
              </li>
            ))}
          </ul>
          <h2 className={styles.subheading}>バックアップ</h2>
          <ul className={styles.list}>
            {(voiceprints?.backups ?? []).map((backup) => (
              <li key={backup.id} className={styles.row}>
                <span>
                  {backup.createdAt} · {backup.kind} · {backup.profiles} 人
                </span>
                <Button
                  onClick={() =>
                    void onCommand({
                      type: "RestoreVoiceprints",
                      backupId: backup.id,
                      path: null,
                      passphrase: null,
                    })
                  }
                >
                  復元
                </Button>
              </li>
            ))}
          </ul>
        </section>
      )}

      {tab === "dictionaries" && (
        <section className={styles.panel} aria-label="辞書ライブラリ">
          <div className={styles.toolbar}>
            <Button
              variant="primary"
              onClick={() => {
                const name = window.prompt("辞書名", "追加辞書");
                if (!name) return;
                void onCommand({ type: "CreateDictionary", name });
              }}
            >
              辞書を作成
            </Button>
          </div>
          <ul className={styles.list}>
            {dictionaries.map((dict) => (
              <li key={dict.id} className={styles.row}>
                <button
                  type="button"
                  className={
                    selectedDict === dict.id
                      ? styles.dictActive
                      : styles.dictButton
                  }
                  onClick={() => setSelectedDict(dict.id)}
                >
                  {dict.name}
                  {dict.common ? "（共通）" : ""} · {dict.termCount} 語
                </button>
                <div className={styles.actions}>
                  {!dict.common && (
                    <>
                      <Button
                        onClick={() => {
                          const name = window.prompt("新しい名前", dict.name);
                          if (!name) return;
                          void onCommand({
                            type: "RenameDictionary",
                            dictionaryId: dict.id,
                            name,
                          });
                        }}
                      >
                        改名
                      </Button>
                      <Button
                        onClick={() =>
                          void onCommand({
                            type: "DeleteDictionary",
                            dictionaryId: dict.id,
                          })
                        }
                      >
                        削除
                      </Button>
                    </>
                  )}
                </div>
              </li>
            ))}
          </ul>
          <h2 className={styles.subheading}>用語</h2>
          <div className={styles.toolbar}>
            <input
              className={styles.input}
              type="search"
              value={termQuery}
              placeholder="用語・読み・別名を検索"
              aria-label="用語・読み・別名を検索"
              onChange={(e) => setTermQuery(e.target.value)}
            />
          </div>
          {termError && <p className={styles.warn} role="alert">{termError}</p>}
          <div className={styles.toolbar}>
            <input
              className={styles.input}
              value={termDraft}
              placeholder="用語を追加"
              onChange={(e) => setTermDraft(e.target.value)}
            />
            <Button
              disabled={!selectedDict || !termDraft.trim()}
              onClick={() => {
                void onCommand({
                  type: "AddDictionaryTerm",
                  dictionaryId: selectedDict,
                  term: termDraft.trim(),
                  alias: null,
                });
                setTermDraft("");
              }}
            >
              追加
            </Button>
            <Button
              disabled={!selectedDict}
              onClick={() =>
                void onCommand({
                  type: "SetProjectDictionaries",
                  dictionaryIds: [selectedDict],
                })
              }
            >
              プロジェクトで使う
            </Button>
          </div>
          <div className={styles.toolbar}>
            <textarea
              className={styles.input}
              rows={3}
              value={bulkDraft}
              placeholder={"一括置換（1行1語。reading は tab 区切り）"}
              onChange={(e) => setBulkDraft(e.target.value)}
            />
            <Button
              disabled={!selectedDict || !bulkDraft.trim()}
              onClick={() => {
                const next: DictionaryTerm[] = bulkDraft
                  .split(/\r?\n/)
                  .map((line) => line.trim())
                  .filter(Boolean)
                  .map((line) => {
                    const [term, reading] = line.split(/\t/);
                    return {
                      term: (term ?? "").trim(),
                      reading: reading?.trim() || null,
                      aliases: [],
                      boost: null,
                    };
                  })
                  .filter((t) => t.term.length > 0);
                void onCommand({
                  type: "SetDictionaryTerms",
                  dictionaryId: selectedDict,
                  terms: next,
                }).then(() => setBulkDraft(""));
              }}
            >
              一覧を置き換え
            </Button>
          </div>
          <ul className={styles.list}>
            {filteredTerms.map((term) => (
              <li key={`${term.term}-${term.reading}`} className={styles.row}>
                <span>
                  {term.term}
                  {term.reading ? `（${term.reading}）` : ""}
                  {term.aliases.length > 0
                    ? ` · 別名 ${term.aliases.join("/")}`
                    : ""}
                </span>
                <div className={styles.actions}>
                  <Button onClick={() => void editTerm(term)}>用語を編集</Button>
                  <Button onClick={() => setPendingDeleteTerm(term.term)}>削除</Button>
                </div>
              </li>
            ))}
            {filteredTerms.length === 0 && (
              <li className={styles.empty}>
                {terms.length === 0
                  ? "この辞書には用語がありません。"
                  : "検索条件に一致する用語はありません。"}
              </li>
            )}
          </ul>
          {pendingDeleteTerm !== null && (
            <ConfirmDialog
              title="辞書の用語を削除します"
              body={`「${pendingDeleteTerm}」を辞書から削除します。次回の認識エンジン再生成後、辞書の置換対象から外れます。`}
              confirmLabel="削除する"
              onCancel={() => setPendingDeleteTerm(null)}
              onConfirm={() => void deletePendingTerm()}
            />
          )}
        </section>
      )}

      {tab === "settings" && (
        <section className={styles.panel} aria-label="設定">
          <h2 className={styles.subheading}>設定の書き出し・取り込み</h2>
          <div className={styles.toolbar}>
            <Button
              onClick={() => {
                void askPath("exportSettings").then((path) => {
                  if (!path) return;
                  void onCommand({ type: "ExportSettings", path });
                });
              }}
            >
              設定を書き出し
            </Button>
            <Button
              onClick={() => {
                void askPath("importSettings").then((path) => {
                  if (!path) return;
                  void onCommand({ type: "ImportSettings", path });
                });
              }}
            >
              設定を取り込み
            </Button>
          </div>
          <h2 className={styles.subheading}>アプリ管理 DB</h2>
          <div className={styles.toolbar}>
            <Button onClick={() => void onCommand({ type: "BackupAppDb" })}>
              DB バックアップ
            </Button>
          </div>
          <ul className={styles.list}>
            {(appDbBackups?.items ?? []).map((item) => (
              <li key={item.id} className={styles.row}>
                <span>
                  {item.createdAt} · 辞書 {item.dictionaries} / 語 {item.terms}
                </span>
                <Button
                  onClick={() =>
                    void onCommand({
                      type: "RestoreAppDb",
                      backupId: item.id,
                    })
                  }
                >
                  復元
                </Button>
              </li>
            ))}
          </ul>
        </section>
      )}
    </WorkspaceShell>
  );
}
