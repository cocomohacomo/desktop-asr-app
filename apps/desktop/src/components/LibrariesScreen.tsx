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
  BackupsView,
  KeyBinding,
  StatusView,
  VoiceprintBackupView,
  VoiceprintLibraryView,
  VoiceprintProfileView,
} from "@desktop-asr/contract";
import type { SettingsPathKind } from "../app/pathKinds.ts";
import { formatDateTime } from "../app/format.ts";
import { useEffect, useMemo, useRef, useState } from "react";
import { downloadBytes } from "../app/download.ts";
import {
  BookOpen,
  BookPlus,
  DatabaseBackup,
  Library,
  ShieldCheck,
  UserRound,
} from "lucide-react";
import { Button } from "./Button.tsx";
import { csvBytes, csvFileName } from "../app/dictionaryCsv.ts";
import {
  DictionaryCreateDialog,
  DictionaryCsvActions,
  DictionaryEditDialog,
  type CsvToImport,
} from "./DictionaryDialogs.tsx";
import {
  orderedSelection,
  sameSelection,
} from "../app/dictionaryLibrary.ts";
import { AsrSettingsPane, type AsrSettingsPaneProps } from "./AsrSettingsPane.tsx";
import type { Backend } from "../backend/index.ts";
import { loadLineHeight, saveLineHeight } from "../app/lineHeight.ts";
import { loadPartialRate, savePartialRate } from "../app/typewriter.ts";
import { loadPref, savePref } from "../app/localPref.ts";
import { SHOW_SPEAKERS_KEY, useDisplayImported } from "../app/displayPrefs.ts";
import { loadTimelineZoom, saveTimelineZoom } from "../app/timelineView.ts";
import { keysLabel, resolveBindings } from "../app/keyboardShortcuts.ts";
import { VoiceprintDeleteDialog } from "./VoiceprintList.tsx";
import styles from "./LibrariesScreen.module.css";
import ws from "./WorkspaceCards.module.css";
import {
  WorkspaceShell,
  type WorkspaceNavHandlers,
} from "./WorkspaceShell.tsx";
import { tr } from "../i18n.ts";

export type LibraryTab = "voiceprints" | "dictionaries" | "settings";

/** APP-12〜14 のページ見出し（範囲・題・説明）。 */
function voiceprintStateLabel(
  state: VoiceprintLibraryView["state"] | undefined,
): string {
  if (!state) return tr("librariesScreen.voiceprintStateLabel");
  switch (state.kind) {
    case "ready":
      return tr("librariesScreen.readyVoiceprintStateLabel");
    case "loading":
      return tr("librariesScreen.loadingVoiceprintStateLabel");
    case "unavailable":
      return tr("librariesScreen.unavailableVoiceprintStateLabel", { reason: state.reason });
    case "accessDenied":
      return tr("librariesScreen.accessDeniedVoiceprintStateLabel", { reason: state.reason });
  }
}

function featureStateLabel(entry: FeatureEntry | undefined): string {
  if (!entry) return tr("librariesScreen.voiceprintStateLabel");
  switch (entry.state.kind) {
    case "available":
      return tr("librariesScreen.readyVoiceprintStateLabel");
    case "experimental":
      return tr("librariesScreen.experimentalFeatureStateLabel");
    case "modelDependent":
      return tr("librariesScreen.modelDependentFeatureStateLabel");
    case "unverified":
      return tr("librariesScreen.unverifiedFeatureStateLabel");
    case "unavailable":
      return tr("librariesScreen.unavailableVoiceprintStateLabel", { reason: entry.state.reason });
  }
}

/** モデルへの辞書の反映の状態。 */
function engineApplyLabel(apply: SettingsApply | undefined): string {
  switch (apply?.kind) {
    case "applying":
      return tr("librariesScreen.applyingEngineApplyLabel");
    case "waitingForIdle":
      return tr("librariesScreen.waitingForIdleEngineApplyLabel");
    case "failed":
      return tr("librariesScreen.failedEngineApplyLabel", { reason: apply.reason });
    case "applied":
      return tr("librariesScreen.appliedEngineApplyLabel");
    default:
      return "";
  }
}

const PAGE: Record<LibraryTab, { title: string; description: string }> = {
  voiceprints: {
    title: tr("common.speakerLibrary"),
    description:
      tr("librariesScreen.voiceprintsDescription"),
  },
  dictionaries: {
    title: tr("common.dictionaryLibrary"),
    description: tr("librariesScreen.dictionariesDescription"),
  },
  settings: {
    title: tr("common.settings"),
    description: tr("librariesScreen.settingsDescription"),
  },
};

export interface LibrariesScreenProps {
  tab: LibraryTab;
  voiceprints: VoiceprintLibraryView | null;
  dictionaries: DictionaryView[];
  dictionaryTerms: {
    dictionaryId: string;
    terms: DictionaryTerm[];
    categories: string[];
  } | null;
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
    kind: SettingsPathKind,
  ) => Promise<string | null>;
  /** 声紋のバックアップを作る・戻すときのパスフレーズ。やめたら null。 */
  askPassphrase: (purpose: "backup" | "restore") => Promise<string | null>;
  /** 設定の置き場所の一覧から、変える画面へ移る（C2）。 */
  /** エンジンの状態（設定の「認識エンジンの状態」に出す）。 */
  status?: StatusView | null;
  /** 編集中のプロジェクトの名前（設定の「〇〇のみ」の見出し）。 */
  projectName?: string | null;
  /** キーボードショートカットの変更。 */
  keyBindings?: KeyBinding[];
  /** 自動保存・バックアップ間隔。 */
  backups?: BackupsView | null;
  /** 入力レベルの確認でレベルを受け取る（A4）。 */
  backend?: Backend;
  /** 書き出し先を選ぶ（CSV の書き出し）。無ければダウンロードする。 */
  askExportPath?: (
    suggested: string,
    filter: { label: string; extensions: readonly string[] },
  ) => Promise<string | null>;
  /** 画面の下に短い知らせを出す。 */
  notify?: (message: string, level?: "info" | "warning" | "error") => void;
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
  backend,
  status = null,
  keyBindings = [],
  backups = null,
  askExportPath,
  notify,
  projectName = null,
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
  const createDictionary = async (
    name: string,
    initial: DictionaryTerm[],
    csv: CsvToImport | null,
  ) => {
    const before = new Set(latestDictionaries.current.map((d) => d.id));
    const result = await onCommand({ type: "CreateDictionary", name });
    if (result.status === "rejected") return;
    // 忙しいと一覧の更新が遅れる。すぐ諦めると、入力した用語が黙って入らない。
    for (let i = 0; i < 400; i += 1) {
      const created = latestDictionaries.current.find((d) => !before.has(d.id));
      if (created) {
        setSelectedDict(created.id);
        if (initial.length > 0) {
          await onCommand({ type: "SetDictionaryTerms", dictionaryId: created.id, terms: initial });
        }
        if (csv) {
          // 規則に合わない行があれば辞書は空のまま残り、理由が知らせに出る（編集から取り込み直せる）。
          await onCommand({
            type: "ImportDictionaryCsv",
            dictionaryId: created.id,
            source: csv,
            replace: false,
          });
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

  // onCommand は親の描画ごとに作り直される。依存に入れると、用語の応答で親が描き直す
  // たびに要求し直して止まらなくなる（モックは同期で応答するので画面が固まる）。
  const latestCommand = useRef(onCommand);
  latestCommand.current = onCommand;
  useEffect(() => {
    if (tab === "dictionaries" && selectedDict) {
      void latestCommand.current({
        type: "RequestDictionaryTerms",
        dictionaryId: selectedDict,
      });
    }
  }, [tab, selectedDict]);

  // OS のドロップの購読は、Backend が替わらない限り同じ関数を渡す（描画ごとに購読し直さない）。
  const onFileDrop = useMemo(
    () => (backend?.onFileDrop ? backend.onFileDrop.bind(backend) : undefined),
    [backend],
  );
  /** 一覧から書き出す辞書（語の一覧が届くのを待っている）。 */
  const [exporting, setExporting] = useState<{ id: string; name: string; before: unknown } | null>(
    null,
  );
  const exportDictionary = (dict: DictionaryView) => {
    // 届く語の一覧は 1 つの辞書の分だけなので、編集する辞書もそろえる。
    setSelectedDict(dict.id);
    setExporting({ id: dict.id, name: dict.name, before: dictionaryTerms });
    void onCommand({ type: "RequestDictionaryTerms", dictionaryId: dict.id });
  };
  useEffect(() => {
    if (!exporting || dictionaryTerms === exporting.before) return;
    if (dictionaryTerms?.dictionaryId !== exporting.id) return;
    setExporting(null);
    void exportCsv(csvFileName(exporting.name), csvBytes(dictionaryTerms.terms));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [exporting, dictionaryTerms]);
  const exportCsv = async (fileName: string, data: Uint8Array) => {
    if (backend?.writeFile && askExportPath) {
      const path = await askExportPath(fileName, { label: "CSV", extensions: ["csv"] });
      if (!path) return;
      try {
        await backend.writeFile(path, data);
        notify?.(tr("librariesScreen.exportCsvNotify", { path }));
      } catch {
        notify?.(tr("librariesScreen.exportCsvNotify2"), "error");
      }
      return;
    }
    downloadBytes(fileName, data, "text/csv");
    notify?.(tr("librariesScreen.exportCsvNotify3", { fileName }));
  };

  const profiles = voiceprints?.profiles ?? [];
  const [removingVoiceprint, setRemovingVoiceprint] = useState<VoiceprintProfileView | null>(null);
  /** 声紋をバックアップから戻す。パスフレーズ付きは、先にパスフレーズを尋ねる（空のままなら理由が知らせに出る）。 */
  const restoreVoiceprints = async (backup: VoiceprintBackupView) => {
    const passphrase = backup.kind === "passphrase" ? await askPassphrase("restore") : "";
    if (passphrase === null) return;
    await onCommand({
      type: "RestoreVoiceprints",
      backupId: backup.id,
      path: null,
      passphrase: passphrase || null,
    });
  };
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
            <section className={ws.card} aria-label={tr("librariesScreen.label")}>
              <h2 className={ws.cardTitle}>
                <ShieldCheck size={18} aria-hidden="true" />
                {tr("librariesScreen.label")}
              </h2>
              <p className={ws.cardText}>
                {voiceprintStateLabel(voiceprints?.state)}
                {voiceprints?.working ? tr("librariesScreen.text") : ""}
              </p>
              <p className={ws.cardMeta}>
                {tr("librariesScreen.text2", { featureStateLabel: featureStateLabel(
                  features.find((f) => f.key === "voiceprint"),
                ), count: profiles.length })}
              </p>
              <Button
                className={ws.cardAction}
                disabled={voiceprints?.working}
                onClick={() => void onCommand({ type: "RefreshVoiceprints" })}
              >
                {tr("librariesScreen.text3")}
              </Button>
            </section>
            <section className={ws.card} aria-label={tr("librariesScreen.label2")}>
              <h2 className={ws.cardTitle}>
                <UserRound size={18} aria-hidden="true" />
                {tr("librariesScreen.label2")}
              </h2>
              <p className={ws.cardText}>
                {tr("librariesScreen.text4", { keysLabel: keysLabel(resolveBindings(keyBindings), "commandMenu") })}
              </p>
              {onReturnToEditor && (
                <Button className={ws.cardAction} onClick={onReturnToEditor}>
                  {tr("common.backToEditor")}
                </Button>
              )}
            </section>
            <section className={ws.card} aria-label={tr("librariesScreen.label3")}>
              <h2 className={ws.cardTitle}>
                <DatabaseBackup size={18} aria-hidden="true" />
                {tr("librariesScreen.label3")}
              </h2>
              <p className={ws.cardText}>
                {tr("librariesScreen.text5")}
              </p>
              <p className={ws.cardMeta}>
                {tr("librariesScreen.text6", { count: (voiceprints?.backups ?? []).length })}
              </p>
              <Button
                className={ws.cardAction}
                onClick={() => {
                  void askPassphrase("backup").then((passphrase) => {
                    if (passphrase === null) return;
                    void onCommand({
                      type: "BackupVoiceprints",
                      passphrase: passphrase || null,
                    });
                  });
                }}
              >
                {tr("librariesScreen.text7")}
              </Button>
            </section>
          </div>
          <section className={ws.panel} aria-label={tr("librariesScreen.label4")}>
            <h2 className={ws.panelTitle}>{tr("librariesScreen.label4")}</h2>
            {removingVoiceprint && (
              <VoiceprintDeleteDialog
                name={removingVoiceprint.displayName}
                onCancel={() => setRemovingVoiceprint(null)}
                onConfirm={() => {
                  setRemovingVoiceprint(null);
                  void onCommand({ type: "DeleteVoiceprint", profileId: removingVoiceprint.id });
                }}
              />
            )}
            {profiles.length === 0 && (
              <p className={styles.meta}>{tr("librariesScreen.text8")}</p>
            )}
            <ul className={styles.list}>
              {profiles.map((profile) => (
                <li key={profile.id} className={styles.row}>
                  <div>
                    <div className={styles.name}>{profile.displayName}</div>
                    <div className={styles.meta}>
                      {tr("librariesScreen.text11", { samples: profile.samples, seconds: profile.seconds, value: profile.active ? tr("librariesScreen.text9") : tr("librariesScreen.text10") })}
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
                      {profile.active ? tr("common.off") : tr("common.on")}
                    </Button>
                    <Button
                      onClick={() => {
                        const name = window.prompt(
                          tr("librariesScreen.namePrompt"),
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
                      {tr("librariesScreen.text12")}
                    </Button>
                    <Button
                      onClick={() => setRemovingVoiceprint(profile)}
                    >
                      {tr("common.delete")}
                    </Button>
                  </div>
                </li>
              ))}
            </ul>
          </section>
          <section className={ws.panel} aria-label={tr("librariesScreen.label5")}>
            <h2 className={ws.panelTitle}>{tr("common.backup")}</h2>
            {(voiceprints?.backups ?? []).length === 0 && (
              <p className={styles.meta}>{tr("librariesScreen.text13")}</p>
            )}
            <ul className={styles.list}>
              {(voiceprints?.backups ?? []).map((backup) => (
                <li key={backup.id} className={styles.row}>
                  <span>
                    {tr("librariesScreen.text16", { dateTime: formatDateTime(backup.createdAt), value: backup.kind === "passphrase"
                      ? tr("librariesScreen.text14")
                      : tr("librariesScreen.text15"), profiles: backup.profiles })}
                  </span>
                  <Button
                    onClick={() => void restoreVoiceprints(backup)}
                  >
                    {tr("common.restore")}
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
            <section className={ws.card} aria-label={tr("librariesScreen.label6")}>
              <h2 className={ws.cardTitle}>
                <BookPlus size={18} aria-hidden="true" />
                {tr("librariesScreen.label6")}
              </h2>
              <p className={ws.cardText}>
                {tr("librariesScreen.text17")}
              </p>
              <Button
                className={ws.cardAction}
                variant="primary"
                onClick={() => setDictWindow({ kind: "create" })}
              >
                {tr("librariesScreen.text18")}
              </Button>
            </section>
            <section className={ws.card} aria-label={tr("librariesScreen.label7")}>
              <h2 className={ws.cardTitle}>
                <BookOpen size={18} aria-hidden="true" />
                {tr("librariesScreen.label7")}
              </h2>
              <select
                className={styles.dictSelect}
                aria-label={tr("librariesScreen.label8")}
                value={selectedDict}
                onChange={(event) => setSelectedDict(event.target.value)}
              >
                {dictionaries.map((dict) => (
                  <option key={dict.id} value={dict.id}>
                    {tr("librariesScreen.text19", { name: dict.name, value: dict.common ? tr("common.sharedMark") : "", termCount: dict.termCount })}
                  </option>
                ))}
              </select>
              <p className={ws.cardMeta}>
                {tr("librariesScreen.text20", { count: commonDicts.length, count2: dictionaries.length - commonDicts.length, reduce: dictionaries.reduce((n, d) => n + d.termCount, 0) })}
              </p>
              <Button
                className={ws.cardAction}
                disabled={!selected}
                onClick={() => setDictWindow({ kind: "edit" })}
              >
                {tr("librariesScreen.text21")}
              </Button>
            </section>
            <section className={ws.card} aria-label={tr("librariesScreen.label9")}>
              <h2 className={ws.cardTitle}>
                <Library size={18} aria-hidden="true" />
                {tr("librariesScreen.label9")}
              </h2>
              <ul className={styles.activeList}>
                {commonDicts.map((dict) => (
                  <li key={dict.id}>
                    {dict.name} <span className={styles.tag}>{tr("librariesScreen.text22")}</span>
                  </li>
                ))}
                {activeDicts.map((dict) => (
                  <li key={dict.id} className={dict.available ? "" : styles.unavailable}>
                    {dict.name}
                    {!dict.available && (
                      <span className={styles.tag}>{tr("librariesScreen.text23")}</span>
                    )}
                  </li>
                ))}
                {commonDicts.length + activeDicts.length === 0 && <li>{tr("common.none")}</li>}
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
                    ? tr("librariesScreen.title")
                    : tr("librariesScreen.title2"))
                }
                onClick={() =>
                  void onCommand({
                    type: "SetProjectDictionaries",
                    dictionaryIds: orderedSelection(dictionaries, checkedDicts),
                  })
                }
              >
                {tr("librariesScreen.text24")}
              </Button>
            </section>
          </div>
          <section className={ws.panel} aria-label={tr("librariesScreen.label10")}>
            <div className={ws.panelHead}>
              <h2 className={ws.panelTitle}>{tr("librariesScreen.label10")}</h2>
              <span className={ws.spacer} />
              <span className={styles.hint}>
                {tr("librariesScreen.text25")}
              </span>
            </div>
            <ul className={styles.list}>
              {dictionaries.map((dict) => {
                const active = dict.common || activeIds.includes(dict.id);
                const checked = dict.common || checkedDicts.has(dict.id);
                const state = dict.common
                  ? null
                  : checked && !active
                    ? tr("librariesScreen.state")
                    : !checked && active
                      ? tr("librariesScreen.state2")
                      : active
                        ? tr("librariesScreen.state3")
                        : null;
                return (
                  <li key={dict.id} className={styles.row}>
                    <label className={styles.dictCheck}>
                      <input
                        type="checkbox"
                        checked={checked}
                        disabled={dict.common}
                        title={dict.common ? tr("librariesScreen.checkboxTitle") : undefined}
                        onChange={(event) => {
                          const next = new Set(checkedDicts);
                          if (event.target.checked) next.add(dict.id);
                          else next.delete(dict.id);
                          setCheckedDicts(next);
                        }}
                      />
                      <span className={styles.dictName}>{dict.name}</span>
                      {dict.common && <span className={styles.tag}>{tr("librariesScreen.text22")}</span>}
                      {state && (
                        <span
                          className={[
                            styles.tag,
                            state === tr("librariesScreen.state3") ? styles.tagOn : styles.tagPending,
                          ].join(" ")}
                        >
                          {state}
                        </span>
                      )}
                      <span className={styles.count}>{tr("librariesScreen.text26", { termCount: dict.termCount })}</span>
                    </label>
                    <div className={styles.actions}>
                      <DictionaryCsvActions
                        dictionary={dict}
                        onExport={() => exportDictionary(dict)}
                        onCommand={(command) => {
                          setSelectedDict(dict.id);
                          return onCommand(command);
                        }}
                      />
                      <Button
                        onClick={() => {
                          setSelectedDict(dict.id);
                          setDictWindow({ kind: "edit" });
                        }}
                      >
                        {tr("librariesScreen.text27")}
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
              onCreate={(name, initial, csv) => {
                setDictWindow(null);
                void createDictionary(name, initial, csv);
              }}
              onFileDrop={onFileDrop}
            />
          )}
          {dictWindow?.kind === "edit" && selected && (
            <DictionaryEditDialog
              dictionary={selected}
              dictionaries={dictionaries}
              terms={terms}
              categories={
                dictionaryTerms?.dictionaryId === selectedDict ? dictionaryTerms.categories : []
              }
              onCommand={onCommand}
              onClose={() => setDictWindow(null)}
              onExportCsv={exportCsv}
              onFileDrop={onFileDrop}
            />
          )}
        </>
      )}

      {tab === "settings" && (
        <WorkspaceSettings
          settings={asrSettings}
          features={features}
          voiceprints={voiceprints}
          status={status}
          inputDevices={inputDevices}
          backend={backend}
          keyBindings={keyBindings}
          backups={backups}
          appDbBackups={appDbBackups}
          askPath={askPath}
          onCommand={onCommand}
          onOpenLibrary={(next) => nav.onLibrary(next)}
          projectName={projectName ?? null}
        />
      )}
    </WorkspaceShell>
  );
}

/**
 * ワークスペースの設定（APP-14）。編集画面の歯車と同じ設定の画面を、ここでは画面いっぱいに出す。
 * この PC の表示の好み（行間・文字送り・話者名・拡大率）は、編集画面が開くときに読み直す。
 */
function WorkspaceSettings(
  props: Omit<
    AsrSettingsPaneProps,
    | "lineHeight"
    | "onLineHeight"
    | "partialRate"
    | "onPartialRate"
    | "showSpeakers"
    | "onShowSpeakers"
    | "timelineZoom"
    | "onTimelineZoom"
  >,
) {
  const [lineHeight, setLineHeight] = useState(loadLineHeight);
  const [partialRate, setPartialRate] = useState(loadPartialRate);
  const [showSpeakers, setShowSpeakers] = useState(() => loadPref(SHOW_SPEAKERS_KEY) !== "0");
  const [timelineZoom, setTimelineZoom] = useState(loadTimelineZoom);
  useDisplayImported(() => {
    setShowSpeakers(loadPref(SHOW_SPEAKERS_KEY) !== "0");
    setTimelineZoom(loadTimelineZoom());
    setPartialRate(loadPartialRate());
    setLineHeight(loadLineHeight());
  });
  return (
    <div className={styles.settingsPage}>
      <AsrSettingsPane
        {...props}
        page
        lineHeight={lineHeight}
        onLineHeight={(value) => {
          setLineHeight(value);
          saveLineHeight(value);
        }}
        partialRate={partialRate}
        onPartialRate={(rate) => {
          setPartialRate(rate);
          savePartialRate(rate);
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
      />
    </div>
  );
}
