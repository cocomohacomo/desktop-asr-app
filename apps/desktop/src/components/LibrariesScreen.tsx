import type {
  AsrSettingsView,
  SettingsApply,
  CommandResult,
  AppDbBackupsView,
  Command,
  DictionaryTerm,
  DictionaryView,
  FeatureEntry,
  InputDevicesView,
  VoiceprintLibraryView,
} from "@desktop-asr/contract";
import { formatDateTime } from "../app/format.ts";
import { useEffect, useRef, useState } from "react";
import {
  ArrowLeftRight,
  BookOpen,
  BookPlus,
  DatabaseBackup,
  Library,
  Mic,
  ShieldCheck,
  UserRound,
} from "lucide-react";
import { Button } from "./Button.tsx";
import { DictionaryCreateDialog, DictionaryEditDialog } from "./DictionaryDialogs.tsx";
import {
  orderedSelection,
  sameSelection,
} from "../app/dictionaryLibrary.ts";
import { InputDevicePanel } from "./InputDevicePanel.tsx";
import { SettingsMap } from "./SettingsMap.tsx";
import type { Backend } from "../backend/index.ts";
import {
  INPUT_DEVICE_ANCHOR,
  SETTINGS_EXPORT_ANCHOR,
  type SettingTarget,
} from "../app/settingsMap.ts";
import styles from "./LibrariesScreen.module.css";
import ws from "./WorkspaceCards.module.css";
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

/** モデルへの辞書の反映の状態。 */
function engineApplyLabel(apply: SettingsApply | undefined): string {
  switch (apply?.kind) {
    case "applying":
      return "モデルを読み込み直しています…";
    case "waitingForIdle":
      return "認識が終わったらモデルを読み込み直します";
    case "failed":
      return `モデルに反映できませんでした: ${apply.reason}`;
    case "applied":
      return "モデルに反映済み";
    default:
      return "";
  }
}

const PAGE: Record<LibraryTab, { title: string; description: string }> = {
  voiceprints: {
    title: "話者ライブラリ",
    description:
      "話者割当はプロジェクト、声紋本体は ASR ライブラリの暗号化声紋ストア（この PC）で管理します。",
  },
  dictionaries: {
    title: "辞書ライブラリ",
    description: "辞書を作成・編集し、使う辞書を選んで有効にします。",
  },
  settings: {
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
  /** プロジェクトの認識設定（有効な辞書とモデルへの反映の状態）。 */
  asrSettings?: AsrSettingsView | null;
  /** 辞書を有効化できない理由（プロジェクトが開いていないなど）。 */
  activationBlocked?: string | null;
  features: FeatureEntry[];
  appDbBackups: AppDbBackupsView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
  nav: WorkspaceNavHandlers;
  inputDevices: InputDevicesView | null;
  /** プロジェクトが開いているとき、編集画面へ戻る。 */
  onReturnToEditor?: () => void;
  askPath: (
    kind: "exportSettings" | "importSettings",
  ) => Promise<string | null>;
  askPassphrase: () => Promise<string | null>;
  /** 設定の置き場所の一覧から、変える画面へ移る（C2）。 */
  onOpenSetting?: (target: SettingTarget) => void;
  /** 入力レベルの確認でレベルを受け取る（A4）。 */
  backend?: Backend;
}

/** APP-12 / APP-13 / APP-14 補助画面。 */
export function LibrariesScreen({
  tab,
  voiceprints,
  dictionaries,
  dictionaryTerms,
  asrSettings = null,
  activationBlocked = null,
  features,
  appDbBackups,
  onCommand,
  nav,
  inputDevices,
  onReturnToEditor,
  askPath,
  askPassphrase,
  onOpenSetting,
  backend,
}: LibrariesScreenProps) {
  const [selectedDict, setSelectedDict] = useState(
    dictionaries.find((d) => !d.common)?.id ?? dictionaries[0]?.id ?? "",
  );
  /** 辞書のウィンドウ（作成・編集）。 */
  const [dictWindow, setDictWindow] = useState<{ kind: "create" | "edit" } | null>(null);
  /** いま有効な追加辞書（プロジェクトで使う辞書）と、一覧のチェック。 */
  const activeDicts = asrSettings?.projectDictionaries ?? [];
  const activeIds = activeDicts.map((d) => d.id);
  const activeKey = activeIds.join("\n");
  const [checkedDicts, setCheckedDicts] = useState<ReadonlySet<string>>(
    () => new Set(activeIds),
  );
  // 有効な辞書が変わったら（有効化した・別のプロジェクト）、チェックを合わせる。
  useEffect(() => {
    setCheckedDicts(new Set(activeKey ? activeKey.split("\n") : []));
  }, [activeKey]);
  const selectionChanged = !sameSelection(
    orderedSelection(dictionaries, checkedDicts),
    activeIds.filter((id) => dictionaries.some((d) => d.id === id && !d.common)),
  );
  const latestDictionaries = useRef(dictionaries);
  latestDictionaries.current = dictionaries;
  /** 辞書を作り、最初の用語を入れて、編集する辞書に選ぶ（新しい id は一覧の更新で届く）。 */
  const createDictionary = async (name: string, initial: DictionaryTerm[]) => {
    const before = new Set(latestDictionaries.current.map((d) => d.id));
    const result = await onCommand({ type: "CreateDictionary", name });
    if (result.status === "rejected") return;
    for (let i = 0; i < 40; i += 1) {
      const created = latestDictionaries.current.find((d) => !before.has(d.id));
      if (created) {
        setSelectedDict(created.id);
        if (initial.length > 0) {
          await onCommand({ type: "SetDictionaryTerms", dictionaryId: created.id, terms: initial });
        }
        return;
      }
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
  };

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

  const profiles = voiceprints?.profiles ?? [];
  const commonDicts = dictionaries.filter((d) => d.common);
  const selected = dictionaries.find((d) => d.id === selectedDict);
  const terms =
    dictionaryTerms?.dictionaryId === selectedDict ? dictionaryTerms.terms : [];

  return (
    <WorkspaceShell
      active={tab}
      nav={nav}
      title={PAGE[tab].title}
      description={PAGE[tab].description}
    >
      {tab === "voiceprints" && (
        <>
          <div className={ws.cards}>
            <section className={ws.card} aria-label="声紋の状態">
              <h2 className={ws.cardTitle}>
                <ShieldCheck size={18} aria-hidden="true" />
                声紋の状態
              </h2>
              <p className={ws.cardText}>
                {voiceprintStateLabel(voiceprints?.state)}
                {voiceprints?.working ? " · 更新中" : ""}
              </p>
              <p className={ws.cardMeta}>
                声紋機能:{" "}
                {featureStateLabel(
                  features.find((f) => f.key === "voiceprint"),
                )}
                {" · "}登録 {profiles.length} 人
              </p>
              <Button
                className={ws.cardAction}
                disabled={voiceprints?.working}
                onClick={() => void onCommand({ type: "RefreshVoiceprints" })}
              >
                再読込
              </Button>
            </section>
            <section className={ws.card} aria-label="声紋の登録">
              <h2 className={ws.cardTitle}>
                <UserRound size={18} aria-hidden="true" />
                声紋の登録
              </h2>
              <p className={ws.cardText}>
                編集画面で発話にキャレットを置き、Ctrl+Space のコマンドメニューの「声紋を登録」から確認して登録します。
              </p>
              {onReturnToEditor && (
                <Button className={ws.cardAction} onClick={onReturnToEditor}>
                  編集画面に戻る
                </Button>
              )}
            </section>
            <section className={ws.card} aria-label="声紋のバックアップ">
              <h2 className={ws.cardTitle}>
                <DatabaseBackup size={18} aria-hidden="true" />
                声紋のバックアップ
              </h2>
              <p className={ws.cardText}>
                パスフレーズ付き、またはこの PC 用に暗号化して保存します。
              </p>
              <p className={ws.cardMeta}>
                バックアップ {(voiceprints?.backups ?? []).length} 件
              </p>
              <Button
                className={ws.cardAction}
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
            </section>
          </div>
          <section className={ws.panel} aria-label="登録済みの話者">
            <h2 className={ws.panelTitle}>登録済みの話者</h2>
            {profiles.length === 0 && (
              <p className={styles.meta}>登録済みの声紋はありません。</p>
            )}
            <ul className={styles.list}>
              {profiles.map((profile) => (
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
          </section>
          <section className={ws.panel} aria-label="声紋のバックアップ一覧">
            <h2 className={ws.panelTitle}>バックアップ</h2>
            {(voiceprints?.backups ?? []).length === 0 && (
              <p className={styles.meta}>バックアップはまだありません。</p>
            )}
            <ul className={styles.list}>
              {(voiceprints?.backups ?? []).map((backup) => (
                <li key={backup.id} className={styles.row}>
                  <span>
                    {formatDateTime(backup.createdAt)} ·{" "}
                    {backup.kind === "passphrase"
                      ? "パスフレーズ用"
                      : "この PC 用"}{" "}
                    · {backup.profiles} 人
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
        </>
      )}

      {tab === "dictionaries" && (
        <>
          <div className={ws.cards}>
            <section className={ws.card} aria-label="辞書を作成">
              <h2 className={ws.cardTitle}>
                <BookPlus size={18} aria-hidden="true" />
                辞書を作成
              </h2>
              <p className={ws.cardText}>
                用途ごとに追加辞書を作り、使う辞書を有効にして使い分けます。
              </p>
              <Button
                className={ws.cardAction}
                variant="primary"
                onClick={() => setDictWindow({ kind: "create" })}
              >
                辞書を作成…
              </Button>
            </section>
            <section className={ws.card} aria-label="辞書を編集">
              <h2 className={ws.cardTitle}>
                <BookOpen size={18} aria-hidden="true" />
                辞書を編集
              </h2>
              <select
                className={styles.dictSelect}
                aria-label="編集する辞書"
                value={selectedDict}
                onChange={(event) => setSelectedDict(event.target.value)}
              >
                {dictionaries.map((dict) => (
                  <option key={dict.id} value={dict.id}>
                    {dict.name}
                    {dict.common ? "（共通）" : ""} · {dict.termCount} 語
                  </option>
                ))}
              </select>
              <p className={ws.cardMeta}>
                共通辞書 {commonDicts.length} 件 · 追加辞書{" "}
                {dictionaries.length - commonDicts.length} 件 · 合計{" "}
                {dictionaries.reduce((n, d) => n + d.termCount, 0)} 語
              </p>
              <Button
                className={ws.cardAction}
                disabled={!selected}
                onClick={() => setDictWindow({ kind: "edit" })}
              >
                辞書を編集…
              </Button>
            </section>
            <section className={ws.card} aria-label="有効な辞書">
              <h2 className={ws.cardTitle}>
                <Library size={18} aria-hidden="true" />
                有効な辞書
              </h2>
              <ul className={styles.activeList}>
                {commonDicts.map((dict) => (
                  <li key={dict.id}>
                    {dict.name} <span className={styles.tag}>共通</span>
                  </li>
                ))}
                {activeDicts.map((dict) => (
                  <li key={dict.id} className={dict.available ? "" : styles.unavailable}>
                    {dict.name}
                    {!dict.available && (
                      <span className={styles.tag}>この PC に無い</span>
                    )}
                  </li>
                ))}
                {commonDicts.length + activeDicts.length === 0 && <li>なし</li>}
              </ul>
              <p className={ws.cardMeta} role="status">
                {activationBlocked ?? engineApplyLabel(asrSettings?.engine)}
              </p>
              <Button
                className={ws.cardAction}
                variant="primary"
                disabled={Boolean(activationBlocked) || !selectionChanged}
                title={
                  activationBlocked ??
                  (selectionChanged
                    ? "一覧でチェックした辞書を有効にし、モデルを読み込み直します"
                    : "一覧のチェックを変えると有効化できます")
                }
                onClick={() =>
                  void onCommand({
                    type: "SetProjectDictionaries",
                    dictionaryIds: orderedSelection(dictionaries, checkedDicts),
                  })
                }
              >
                辞書を有効化
              </Button>
            </section>
          </div>
          <section className={ws.panel} aria-label="辞書一覧">
            <div className={ws.panelHead}>
              <h2 className={ws.panelTitle}>辞書一覧</h2>
              <span className={ws.spacer} />
              <span className={styles.hint}>
                チェックした辞書を「辞書を有効化」で使います（共通辞書はいつも有効）
              </span>
            </div>
            <ul className={styles.list}>
              {dictionaries.map((dict) => {
                const active = dict.common || activeIds.includes(dict.id);
                const checked = dict.common || checkedDicts.has(dict.id);
                const state = dict.common
                  ? null
                  : checked && !active
                    ? "有効化待ち"
                    : !checked && active
                      ? "外す予定"
                      : active
                        ? "有効"
                        : null;
                return (
                  <li key={dict.id} className={styles.row}>
                    <label className={styles.dictCheck}>
                      <input
                        type="checkbox"
                        checked={checked}
                        disabled={dict.common}
                        title={dict.common ? "共通辞書はいつも有効です" : undefined}
                        onChange={(event) => {
                          const next = new Set(checkedDicts);
                          if (event.target.checked) next.add(dict.id);
                          else next.delete(dict.id);
                          setCheckedDicts(next);
                        }}
                      />
                      <span className={styles.dictName}>{dict.name}</span>
                      {dict.common && <span className={styles.tag}>共通</span>}
                      {state && (
                        <span
                          className={[
                            styles.tag,
                            state === "有効" ? styles.tagOn : styles.tagPending,
                          ].join(" ")}
                        >
                          {state}
                        </span>
                      )}
                      <span className={styles.count}>{dict.termCount} 語</span>
                    </label>
                    <div className={styles.actions}>
                      <Button
                        onClick={() => {
                          setSelectedDict(dict.id);
                          setDictWindow({ kind: "edit" });
                        }}
                      >
                        編集…
                      </Button>
                    </div>
                  </li>
                );
              })}
            </ul>
          </section>
          {dictWindow?.kind === "create" && (
            <DictionaryCreateDialog
              dictionaries={dictionaries}
              onCancel={() => setDictWindow(null)}
              onCreate={(name, initial) => {
                setDictWindow(null);
                void createDictionary(name, initial);
              }}
            />
          )}
          {dictWindow?.kind === "edit" && selected && (
            <DictionaryEditDialog
              dictionary={selected}
              dictionaries={dictionaries}
              terms={terms}
              onCommand={onCommand}
              onClose={() => setDictWindow(null)}
            />
          )}
        </>
      )}

      {tab === "settings" && (
        <div className={ws.cards}>
          <section className={ws.card} aria-label="音声入力デバイス">
            <h2 className={ws.cardTitle}>
              <Mic size={18} aria-hidden="true" />
              音声入力デバイス
            </h2>
            <p className={ws.cardText}>
              録音に使うデバイスとチャンネルを選び、入力レベルを確認します。
            </p>
            <Button
              className={ws.cardAction}
              onClick={() => {
                const el = window.document.getElementById(INPUT_DEVICE_ANCHOR);
                el?.scrollIntoView({ block: "start" });
                el?.focus({ preventScroll: true });
              }}
            >
              デバイスを選ぶ
            </Button>
          </section>
          <section
            id={SETTINGS_EXPORT_ANCHOR}
            tabIndex={-1}
            className={ws.card}
            aria-label="設定の書き出し・取り込み"
          >
            <h2 className={ws.cardTitle}>
              <ArrowLeftRight size={18} aria-hidden="true" />
              設定の書き出し・取り込み
            </h2>
            <p className={ws.cardText}>
              アプリ共通の設定をファイルに書き出し、別の PC で取り込みます。
            </p>
            <div className={ws.cardActions}>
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
          </section>
          <section className={ws.card} aria-label="アプリ管理 DB">
            <h2 className={ws.cardTitle}>
              <DatabaseBackup size={18} aria-hidden="true" />
              アプリ管理 DB
            </h2>
            <p className={ws.cardText}>
              辞書と用語を保存する DB をバックアップし、必要なときに復元します。
            </p>
            <p className={ws.cardMeta}>
              バックアップ {(appDbBackups?.items ?? []).length} 件
            </p>
            <Button
              className={ws.cardAction}
              onClick={() => void onCommand({ type: "BackupAppDb" })}
            >
              DB バックアップ
            </Button>
          </section>
        </div>
      )}
      {tab === "settings" && (
        <SettingsMap
          onOpen={onOpenSetting}
          editorAvailable={Boolean(onReturnToEditor)}
        />
      )}
      {tab === "settings" && (
        <div id={INPUT_DEVICE_ANCHOR} tabIndex={-1}>
          <InputDevicePanel
            inputDevices={inputDevices}
            onCommand={onCommand}
            backend={backend}
          />
        </div>
      )}
      {tab === "settings" && (
        <section className={ws.panel} aria-label="アプリ管理 DB のバックアップ">
          <h2 className={ws.panelTitle}>アプリ管理 DB のバックアップ</h2>
          {(appDbBackups?.items ?? []).length === 0 && (
            <p className={styles.meta}>バックアップはまだありません。</p>
          )}
          <ul className={styles.list}>
            {(appDbBackups?.items ?? []).map((item) => (
              <li key={item.id} className={styles.row}>
                <span>
                  {formatDateTime(item.createdAt)} · 辞書 {item.dictionaries} /
                  語 {item.terms}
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
