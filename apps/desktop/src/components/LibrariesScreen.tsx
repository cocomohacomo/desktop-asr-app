import { t } from "../locales/index.ts";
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
  if (!state) return t("librariesScreen.voiceprintStateLabel");
  switch (state.kind) {
    case "ready":
      return t("librariesScreen.voiceprintStateLabelReady");
    case "loading":
      return t("librariesScreen.voiceprintStateLabelLoading");
    case "unavailable":
      return t("librariesScreen.voiceprintStateLabelUnavailable", { reason: state.reason });
    case "accessDenied":
      return t("librariesScreen.voiceprintStateLabelAccessDenied", { reason: state.reason });
  }
}

function featureStateLabel(entry: FeatureEntry | undefined): string {
  if (!entry) return t("librariesScreen.voiceprintStateLabel");
  switch (entry.state.kind) {
    case "available":
      return t("librariesScreen.voiceprintStateLabelReady");
    case "experimental":
      return t("librariesScreen.featureStateLabelExperimental");
    case "modelDependent":
      return t("librariesScreen.featureStateLabelModelDependent");
    case "unverified":
      return t("librariesScreen.featureStateLabelUnverified");
    case "unavailable":
      return t("librariesScreen.voiceprintStateLabelUnavailable", { reason: entry.state.reason });
  }
}

/** モデルへの辞書の反映の状態。 */
function engineApplyLabel(apply: SettingsApply | undefined): string {
  switch (apply?.kind) {
    case "applying":
      return t("librariesScreen.engineApplyLabelApplying");
    case "waitingForIdle":
      return t("librariesScreen.engineApplyLabelWaitingForIdle");
    case "failed":
      return t("librariesScreen.engineApplyLabelFailed", { reason: apply.reason });
    case "applied":
      return t("librariesScreen.engineApplyLabelApplied");
    default:
      return "";
  }
}

const PAGE: Record<LibraryTab, { title: string; description: string }> = {
  voiceprints: {
    title: t("common.speakerLibrary"),
    description:
      t("librariesScreen.voiceprintsDescription"),
  },
  dictionaries: {
    title: t("common.dictionaryLibrary"),
    description: t("librariesScreen.dictionariesDescription"),
  },
  settings: {
    title: t("common.settings"),
    description: t("librariesScreen.settingsDescription"),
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
    for (let i = 0; i < 40; i += 1) {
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
        notify?.(t("librariesScreen.csvExported", { path }));
      } catch {
        notify?.(t("librariesScreen.csvExportFailed"), "error");
      }
      return;
    }
    downloadBytes(fileName, data, "text/csv");
    notify?.(t("librariesScreen.csvDownloaded", { fileName }));
  };

  const profiles = voiceprints?.profiles ?? [];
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
            <section className={ws.card} aria-label={t("librariesScreen.voiceprintState")}>
              <h2 className={ws.cardTitle}>
                <ShieldCheck size={18} aria-hidden="true" />
                {t("librariesScreen.voiceprintState")}
              </h2>
              <p className={ws.cardText}>
                {voiceprintStateLabel(voiceprints?.state)}
                {voiceprints?.working ? t("librariesScreen.updating") : ""}
              </p>
              <p className={ws.cardMeta}>
                {t("librariesScreen.voiceprintSummary", { featureStateLabel: featureStateLabel(
                  features.find((f) => f.key === "voiceprint"),
                ), count: profiles.length })}
              </p>
              <Button
                className={ws.cardAction}
                disabled={voiceprints?.working}
                onClick={() => void onCommand({ type: "RefreshVoiceprints" })}
              >
                {t("librariesScreen.reload")}
              </Button>
            </section>
            <section className={ws.card} aria-label={t("librariesScreen.voiceprintEnroll")}>
              <h2 className={ws.cardTitle}>
                <UserRound size={18} aria-hidden="true" />
                {t("librariesScreen.voiceprintEnroll")}
              </h2>
              <p className={ws.cardText}>
                {t("librariesScreen.voiceprintEnrollHint", { keysLabel: keysLabel(resolveBindings(keyBindings), "commandMenu") })}
              </p>
              {onReturnToEditor && (
                <Button className={ws.cardAction} onClick={onReturnToEditor}>
                  {t("common.backToEditor")}
                </Button>
              )}
            </section>
            <section className={ws.card} aria-label={t("librariesScreen.voiceprintBackup")}>
              <h2 className={ws.cardTitle}>
                <DatabaseBackup size={18} aria-hidden="true" />
                {t("librariesScreen.voiceprintBackup")}
              </h2>
              <p className={ws.cardText}>
                {t("librariesScreen.voiceprintBackupHint")}
              </p>
              <p className={ws.cardMeta}>
                {t("librariesScreen.backupCount", { count: (voiceprints?.backups ?? []).length })}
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
                {t("librariesScreen.voiceprintBackupButton")}
              </Button>
            </section>
          </div>
          <section className={ws.panel} aria-label={t("librariesScreen.enrolled")}>
            <h2 className={ws.panelTitle}>{t("librariesScreen.enrolled")}</h2>
            {profiles.length === 0 && (
              <p className={styles.meta}>{t("librariesScreen.enrolledEmpty")}</p>
            )}
            <ul className={styles.list}>
              {profiles.map((profile) => (
                <li key={profile.id} className={styles.row}>
                  <div>
                    <div className={styles.name}>{profile.displayName}</div>
                    <div className={styles.meta}>
                      {t("librariesScreen.sampleSummary", { samples: profile.samples, seconds: profile.seconds, state: profile.active ? t("librariesScreen.identifyOn") : t("librariesScreen.identifyOff") })}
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
                      {profile.active ? t("librariesScreen.off") : t("librariesScreen.on")}
                    </Button>
                    <Button
                      onClick={() => {
                        const name = window.prompt(
                          t("librariesScreen.onClickName"),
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
                      {t("librariesScreen.rename")}
                    </Button>
                    <Button
                      onClick={() =>
                        void onCommand({
                          type: "DeleteVoiceprint",
                          profileId: profile.id,
                        })
                      }
                    >
                      {t("common.delete")}
                    </Button>
                  </div>
                </li>
              ))}
            </ul>
          </section>
          <section className={ws.panel} aria-label={t("librariesScreen.backupList")}>
            <h2 className={ws.panelTitle}>{t("common.backup")}</h2>
            {(voiceprints?.backups ?? []).length === 0 && (
              <p className={styles.meta}>{t("librariesScreen.backupEmpty")}</p>
            )}
            <ul className={styles.list}>
              {(voiceprints?.backups ?? []).map((backup) => (
                <li key={backup.id} className={styles.row}>
                  <span>
                    {t("librariesScreen.backupRow", { createdAt: formatDateTime(backup.createdAt), kind: backup.kind === "passphrase"
                      ? t("librariesScreen.backupPassphrase")
                      : t("librariesScreen.backupDevice"), profiles: backup.profiles })}
                  </span>
                  <Button
                    onClick={() => void restoreVoiceprints(backup)}
                  >
                    {t("common.restore")}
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
            <section className={ws.card} aria-label={t("librariesScreen.dictionaryCreate")}>
              <h2 className={ws.cardTitle}>
                <BookPlus size={18} aria-hidden="true" />
                {t("librariesScreen.dictionaryCreate")}
              </h2>
              <p className={ws.cardText}>
                {t("librariesScreen.dictionaryCreateHint")}
              </p>
              <Button
                className={ws.cardAction}
                variant="primary"
                onClick={() => setDictWindow({ kind: "create" })}
              >
                {t("librariesScreen.dictionaryCreateButton")}
              </Button>
            </section>
            <section className={ws.card} aria-label={t("librariesScreen.dictionaryEdit")}>
              <h2 className={ws.cardTitle}>
                <BookOpen size={18} aria-hidden="true" />
                {t("librariesScreen.dictionaryEdit")}
              </h2>
              <select
                className={styles.dictSelect}
                aria-label={t("librariesScreen.dictionaryToEdit")}
                value={selectedDict}
                onChange={(event) => setSelectedDict(event.target.value)}
              >
                {dictionaries.map((dict) => (
                  <option key={dict.id} value={dict.id}>
                    {t("librariesScreen.dictionaryOption", { name: dict.name, common: dict.common ? t("librariesScreen.commonSuffix") : "", termCount: dict.termCount })}
                  </option>
                ))}
              </select>
              <p className={ws.cardMeta}>
                {t("librariesScreen.dictionarySummary", { common: commonDicts.length, extra: dictionaries.length - commonDicts.length, terms: dictionaries.reduce((n, d) => n + d.termCount, 0) })}
              </p>
              <Button
                className={ws.cardAction}
                disabled={!selected}
                onClick={() => setDictWindow({ kind: "edit" })}
              >
                {t("librariesScreen.dictionaryEditButton")}
              </Button>
            </section>
            <section className={ws.card} aria-label={t("librariesScreen.activeDictionaries")}>
              <h2 className={ws.cardTitle}>
                <Library size={18} aria-hidden="true" />
                {t("librariesScreen.activeDictionaries")}
              </h2>
              <ul className={styles.activeList}>
                {commonDicts.map((dict) => (
                  <li key={dict.id}>
                    {dict.name} <span className={styles.tag}>{t("librariesScreen.commonTag")}</span>
                  </li>
                ))}
                {activeDicts.map((dict) => (
                  <li key={dict.id} className={dict.available ? "" : styles.unavailable}>
                    {dict.name}
                    {!dict.available && (
                      <span className={styles.tag}>{t("librariesScreen.missingTag")}</span>
                    )}
                  </li>
                ))}
                {commonDicts.length + activeDicts.length === 0 && <li>{t("librariesScreen.none")}</li>}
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
                    ? t("librariesScreen.activateTitle")
                    : t("librariesScreen.activateDisabledTitle"))
                }
                onClick={() =>
                  void onCommand({
                    type: "SetProjectDictionaries",
                    dictionaryIds: orderedSelection(dictionaries, checkedDicts),
                  })
                }
              >
                {t("librariesScreen.activate")}
              </Button>
            </section>
          </div>
          <section className={ws.panel} aria-label={t("librariesScreen.dictionaryList")}>
            <div className={ws.panelHead}>
              <h2 className={ws.panelTitle}>{t("librariesScreen.dictionaryList")}</h2>
              <span className={ws.spacer} />
              <span className={styles.hint}>
                {t("librariesScreen.dictionaryListHint")}
              </span>
            </div>
            <ul className={styles.list}>
              {dictionaries.map((dict) => {
                const active = dict.common || activeIds.includes(dict.id);
                const checked = dict.common || checkedDicts.has(dict.id);
                const state = dict.common
                  ? null
                  : checked && !active
                    ? t("librariesScreen.willActivate")
                    : !checked && active
                      ? t("librariesScreen.willDeactivate")
                      : active
                        ? t("librariesScreen.active")
                        : null;
                return (
                  <li key={dict.id} className={styles.row}>
                    <label className={styles.dictCheck}>
                      <input
                        type="checkbox"
                        checked={checked}
                        disabled={dict.common}
                        title={dict.common ? t("librariesScreen.commonAlwaysActive") : undefined}
                        onChange={(event) => {
                          const next = new Set(checkedDicts);
                          if (event.target.checked) next.add(dict.id);
                          else next.delete(dict.id);
                          setCheckedDicts(next);
                        }}
                      />
                      <span className={styles.dictName}>{dict.name}</span>
                      {dict.common && <span className={styles.tag}>{t("librariesScreen.commonTag")}</span>}
                      {state && (
                        <span
                          className={[
                            styles.tag,
                            state === t("librariesScreen.active") ? styles.tagOn : styles.tagPending,
                          ].join(" ")}
                        >
                          {state}
                        </span>
                      )}
                      <span className={styles.count}>{t("librariesScreen.termCount", { termCount: dict.termCount })}</span>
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
                        {t("librariesScreen.editRow")}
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
