import type {
  AppDbBackupsView,
  BackupsView,
  CommandResult,
  AsrSettingsView,
  InputDevicesView,
  KeyBinding,
  Command,
  FeatureEntry,
  FeatureKey,
  StatusView,
  RecognitionMode,
  VoiceprintLibraryView,
} from "@desktop-asr/contract";
import {
  AudioLines,
  ChevronDown,
  ChevronRight,
  Cpu,
  DatabaseBackup,
  Info,
  Keyboard,
  Mic,
  Monitor,
  Save,
  Users,
  X,
  type LucideIcon,
} from "lucide-react";
import { createContext, useContext, useState, type ReactNode } from "react";
import { loadPref, savePref } from "../app/localPref.ts";
import { engineDetails } from "../app/engineDetails.ts";
import {
  DEFAULT_LINE_HEIGHT,
  LINE_HEIGHT_STEP,
  MAX_LINE_HEIGHT,
  MIN_LINE_HEIGHT,
  clampLineHeight,
} from "../app/lineHeight.ts";
import { DEFAULT_PARTIAL_RATE, PARTIAL_RATES } from "../app/typewriter.ts";
import { AboutPanel } from "./AboutPanel.tsx";
import { Button } from "./Button.tsx";
import { InfoTip } from "./InfoTip.tsx";
import { EngineDetails } from "./EngineDetails.tsx";
import { IconButton } from "./IconButton.tsx";
import { Toggle } from "./Toggle.tsx";
import { inputModeUsedText } from "../app/inputModeUsed.ts";
import { formatDateTime } from "../app/format.ts";
import { TIMELINE_ZOOM_PX_PER_SEC } from "../app/timelineView.ts";
import type { Backend } from "../backend/index.ts";
import { InputDevicePanel } from "./InputDevicePanel.tsx";
import { ShortcutSettings } from "./ShortcutSettings.tsx";
import styles from "./AsrSettingsPane.module.css";

const RECOGNITION_MODES: [RecognitionMode, string][] = [
  ["auto", "自動（auto）"],
  ["mix", "まとめて認識（mix）"],
  ["separate", "チャンネル別（separate）"],
];

const RECOGNITION_MODE_HINTS: Record<RecognitionMode, string> = {
  auto: "チャンネルの特性から選びます。判断できなければ mix にします。",
  mix: "全チャンネルを 1 つにまとめて認識します。通常のステレオ録音向け。",
  separate:
    "チャンネルごとに認識し、チャンネルを話者に対応付けます。個別マイク向け。",
};

export interface AsrSettingsPaneProps {
  settings: AsrSettingsView | null;
  features: FeatureEntry[];
  voiceprints?: VoiceprintLibraryView | null;
  /** エンジンの状態（UX-14）。 */
  status?: StatusView | null;
  /** Partial の文字送り（この PC の表示の好み, UX-15）。 */
  partialRate?: number;
  onPartialRate?: (rate: number) => void;
  /** 発話と発話のあいだ（px、この PC の表示の好み）。 */
  lineHeight?: number;
  onLineHeight?: (value: number) => void;
  /** 本文に話者名を表示する（この PC）。 */
  showSpeakers?: boolean;
  onShowSpeakers?: (value: boolean) => void;
  /** タイムラインの拡大率（段階の番号、この PC）。 */
  timelineZoom?: number;
  onTimelineZoom?: (value: number) => void;
  /** 音声入力デバイス（アプリ共通）。 */
  inputDevices?: InputDevicesView | null;
  backend?: Backend;
  /** キーボードショートカットの変更（既定から変えた操作だけ）。 */
  keyBindings?: KeyBinding[] | null;
  /** 自動保存・バックアップ間隔（アプリ共通）。 */
  backups?: BackupsView | null;
  /** アプリ管理 DB のバックアップ。 */
  appDbBackups?: AppDbBackupsView | null;
  /** 設定の書き出し・取り込みの保存先を選ぶ。 */
  askPath?: (kind: "exportSettings" | "importSettings") => Promise<string | null>;
  onCommand: (command: Command) => Promise<CommandResult>;
  onCollapse?: () => void;
  /** 画面いっぱいに置く（ワークスペースの設定）。閉じるボタンを出さない。 */
  page?: boolean;
  /** 話者・辞書のライブラリを開く。 */
  onOpenLibrary?: (tab: "voiceprints" | "dictionaries") => void;
}

/** 機能の状態。使えるときは何も出さない。 */
function featureNote(features: FeatureEntry[], key: FeatureKey): string | null {
  const entry = features.find((f) => f.key === key);
  if (!entry) return null;
  switch (entry.state.kind) {
    case "available":
      return null;
    case "experimental":
      return "試験的";
    case "modelDependent":
      return "モデル依存";
    case "unverified":
      return "未検証";
    case "unavailable":
      return `使えません: ${entry.state.reason}`;
  }
}

/** 使えないときだけ警告色にする。試験的・モデル依存は説明。 */
function featureWarns(features: FeatureEntry[], key: FeatureKey): boolean {
  return features.find((f) => f.key === key)?.state.kind === "unavailable";
}

function applyLabel(apply: AsrSettingsView["engine"]): string {
  switch (apply.kind) {
    case "applied":
      return "反映済み";
    case "waitingForIdle":
      return "認識が止まったら反映";
    case "applying":
      return "反映中";
    case "failed":
      return `反映に失敗: ${apply.reason}`;
  }
}

type ProjectSetting = "normalize" | "english" | "speakers";

/** 画面いっぱいの設定（ワークスペース）では、節を開閉しないカードにする。 */
const CardSections = createContext(false);

/** 歯車のパネルで節を開いているか（この PC に覚える。無ければ既定）。 */
const SECTION_OPEN_KEY = "desktop-asr.settingsSections";
function loadSectionOpen(title: string, fallback: boolean): boolean {
  const raw = loadPref(SECTION_OPEN_KEY);
  if (!raw) return fallback;
  try {
    const value = (JSON.parse(raw) as Record<string, boolean>)[title];
    return typeof value === "boolean" ? value : fallback;
  } catch {
    return fallback;
  }
}
function saveSectionOpen(title: string, open: boolean) {
  let all: Record<string, boolean> = {};
  try {
    all = JSON.parse(loadPref(SECTION_OPEN_KEY) ?? "{}") as Record<string, boolean>;
  } catch {
    all = {};
  }
  all[title] = open;
  savePref(SECTION_OPEN_KEY, JSON.stringify(all));
}

function Section({
  title,
  icon: Icon,
  defaultOpen,
  info,
  scope,
  wide = false,
  children,
}: {
  title: string;
  icon: LucideIcon;
  /** 節ぜんぶがアプリ共通なら、見出しに小さく示す（説明文にしない）。 */
  scope?: "app";
  /** カード表示で横幅いっぱいに置く（項目の多い表など）。 */
  wide?: boolean;
  /** 歯車のパネルで最初に開いておくか（開け閉めはこの PC に覚える）。 */
  defaultOpen: boolean;
  /** 見出しの横の補足（範囲の説明など）。 */
  info?: ReactNode;
  children: ReactNode;
}) {
  const card = useContext(CardSections);
  const [open, setOpenState] = useState(() => loadSectionOpen(title, defaultOpen));
  const setOpen = (next: boolean) => {
    setOpenState(next);
    saveSectionOpen(title, next);
  };
  if (card) {
    return (
      <section className={[styles.card, wide ? styles.cardWide : ""].filter(Boolean).join(" ")} aria-label={title}>
        <h2 className={styles.cardTitle}>
          <Icon size={18} aria-hidden="true" />
          {title}
          {scope === "app" && <span className={styles.scopeTag}>アプリ共通</span>}
          {info && <InfoTip label={`${title}の補足`}>{info}</InfoTip>}
        </h2>
        <div className={styles.cardBody}>{children}</div>
      </section>
    );
  }
  const Chevron = open ? ChevronDown : ChevronRight;
  return (
    <section className={styles.section}>
      <div className={styles.sectionHead}>
        <button
          type="button"
          className={styles.sectionHeader}
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          <Chevron size={14} aria-hidden="true" />
          {title}
          {scope === "app" && <span className={styles.scopeTag}>アプリ共通</span>}
        </button>
        {info && (
          <span className={styles.sectionInfo}>
            <InfoTip label={`${title}の補足`}>{info}</InfoTip>
          </span>
        )}
      </div>
      {open && <div className={styles.sectionBody}>{children}</div>}
    </section>
  );
}

/**
 * 設定のパネル（歯車, APP-15・§16.20.3）。項目はすべて常に見せる。
 * 節は「表示・認識・話者と辞書・エンジン・音声入力・保存・キー・データ」（よく触る表示を先頭に）。
 * 編集画面の歯車とワークスペースの設定で同じものを出し、すべての設定をここで変える。範囲の説明は節見出しの i に置く。各項目の範囲（プロジェクト・共通既定・この PC）は右肩に示す。
 */
export function AsrSettingsPane({
  settings,
  features,
  voiceprints = null,
  status = null,
  partialRate,
  onPartialRate,
  lineHeight,
  onLineHeight,
  onCommand,
  onCollapse,
  onOpenLibrary,
  showSpeakers,
  onShowSpeakers,
  timelineZoom,
  onTimelineZoom,
  inputDevices,
  backend,
  keyBindings,
  backups,
  appDbBackups,
  askPath,
  page = false,
}: AsrSettingsPaneProps) {
  const closeHint = "設定を閉じる（Esc）";
  const [hotwordsDraft, setHotwordsDraft] = useState<string | null>(null);

  const header = (
    <div className={styles.header}>
      <h2 className={styles.title}>
        設定
        <InfoTip label="設定の保存と反映">
          <span>設定を変えると自動で保存します。</span>
          <span>原則として、次に認識を始めたときから効きます。</span>
        </InfoTip>
      </h2>
      <span className={styles.headerTools}>
        {onCollapse && (
          <IconButton icon={X} label={closeHint} onClick={onCollapse} />
        )}
      </span>
    </div>
  );

  const paneClass = [styles.pane, page ? styles.page : ""].filter(Boolean).join(" ");

  // 認識以外の設定（入力・保存・キー・データ）。認識の設定を読み込み中でも出す。
  const extras = (
    <>
      <Section
        title="音声入力"
        icon={Mic}
        defaultOpen={false}
        scope="app"
      >
        <InputDevicePanel
          inputDevices={inputDevices ?? null}
          onCommand={onCommand}
          backend={backend}
        />
      </Section>

      <Section
        title="保存とバックアップ"
        icon={Save}
        defaultOpen={false}
        scope="app"
        info={<span>保存履歴とバックアップの一覧はホームにあります。</span>}
      >
        <SaveSettings backups={backups ?? null} onCommand={onCommand} />
      </Section>

      <Section
        title="キーボードショートカット"
        icon={Keyboard}
        defaultOpen={false}
        scope="app"
        wide
        info={<span>編集画面の下部の「すべてのキー・変更…」からも開けます。</span>}
      >
        <ShortcutSettings overrides={keyBindings ?? []} onCommand={onCommand} />
      </Section>

      <Section
        title="設定とデータの管理"
        icon={DatabaseBackup}
        defaultOpen={false}
        scope="app"
      >
        <div className={styles.field}>
          <span className={styles.label}>設定の書き出し・取り込み</span>
          <div className={styles.inline}>
            <Button
              disabled={!askPath}
              onClick={() => {
                void askPath?.("exportSettings").then((path) => {
                  if (path) void onCommand({ type: "ExportSettings", path });
                });
              }}
            >
              書き出し
            </Button>
            <Button
              disabled={!askPath}
              onClick={() => {
                void askPath?.("importSettings").then((path) => {
                  if (path) void onCommand({ type: "ImportSettings", path });
                });
              }}
            >
              取り込み
            </Button>
          </div>
        </div>
        <div className={styles.field}>
          <div className={styles.fieldHead}>
            <span className={styles.label}>アプリ管理 DB のバックアップ</span>
            <Button onClick={() => void onCommand({ type: "BackupAppDb" })}>
              今すぐ作成
            </Button>
          </div>
          {(appDbBackups?.items ?? []).length === 0 ? (
            <span className={styles.scope}>バックアップはまだありません。</span>
          ) : (
            <ul className={styles.backupList}>
              {(appDbBackups?.items ?? []).map((item) => (
                <li key={item.id} className={styles.backupRow}>
                  <span>
                    {formatDateTime(item.createdAt)} · 辞書 {item.dictionaries} / 語 {item.terms}
                  </span>
                  <Button
                    onClick={() =>
                      void onCommand({ type: "RestoreAppDb", backupId: item.id })
                    }
                  >
                    復元
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </div>
      </Section>

      {backend?.appInfo && (
        <Section title="このアプリについて" icon={Info} defaultOpen={false} scope="app">
          <AboutPanel backend={backend} />
        </Section>
      )}
    </>
  );

  if (!settings) {
    return (
      <CardSections.Provider value={page}>
      <aside className={paneClass} aria-label="設定">
        {!page && header}
        <div className={styles.body}>
          <p className={styles.note}>認識の設定を読み込み中…</p>
          {extras}
        </div>
      </aside>
      </CardSections.Provider>
    );
  }

  const setApp = (
    patch: Partial<{
      english: boolean;
      normalize: boolean;
      speakers: boolean;
      suggestTerms: boolean;
    }>,
  ) =>
    void onCommand({
      type: "SetAsrSettings",
      english: patch.english ?? null,
      normalize: patch.normalize ?? null,
      speakers: patch.speakers ?? null,
      suggestTerms: patch.suggestTerms ?? null,
    });

  const setProject = (setting: ProjectSetting, value: boolean | null) =>
    void onCommand({ type: "SetProjectAsrSetting", setting, value });

  /** 本文の切り替え（プロジェクトで上書き）と、共通既定に戻すリンク。 */
  const projectToggle = (
    setting: ProjectSetting,
    label: string,
    project: boolean | null,
    effective: boolean,
    feature: FeatureKey,
    disabledReason?: string | null,
  ) => {
    const note = disabledReason
      ? "未導入（任意）"
      : featureNote(features, feature);
    const warned = Boolean(disabledReason) || featureWarns(features, feature);
    return (
      <div className={styles.toggleRow}>
        <div className={styles.toggleText}>
          <span className={styles.labelRow}>
            <span className={styles.label}>{label}</span>
            {note && (
              <InfoTip label={`${label}の状態`} tone={warned ? "warn" : "info"}>
                {note}
              </InfoTip>
            )}
          </span>
          <span className={styles.scope}>
            {project == null ? "共通既定" : "プロジェクト"}・
            {effective ? "オン" : "オフ"}
            {project != null && (
              <>
                {" "}
                <button
                  type="button"
                  className={styles.link}
                  onClick={() => setProject(setting, null)}
                >
                  共通に戻す
                </button>
              </>
            )}
          </span>
        </div>
        <Toggle
          checked={effective}
          label={label}
          disabled={Boolean(disabledReason)}
          onChange={(value) => setProject(setting, value)}
        />
      </div>
    );
  };

  const engineRows = engineDetails(
    status ?? null,
    settings,
    features,
    voiceprints,
  );
  const activeProfiles = (voiceprints?.profiles ?? []).filter((p) => p.active);
  const knownIds = settings.knownSpeakers?.map((s) => s.id) ?? null;
  const hotwordsValue = hotwordsDraft ?? settings.hotwords.join("、");

  return (
    <CardSections.Provider value={page}>
    <aside className={paneClass} aria-label="設定">
      {!page && header}
      <div className={styles.body}>
        {settings.storageProblem && (
          <p className={styles.warn}>{settings.storageProblem}</p>
        )}

        <Section title="表示" icon={Monitor} defaultOpen>
            {lineHeight != null && onLineHeight && (
              <div className={styles.field}>
                <div className={styles.fieldHead}>
                  <label className={styles.label} htmlFor="line-height">
                    本文の行間
                  </label>
                  <span className={styles.scope}>この PC</span>
                </div>
                <span className={styles.gapRow}>
                  <input
                    id="line-height"
                    className={styles.input}
                    type="number"
                    min={MIN_LINE_HEIGHT}
                    max={MAX_LINE_HEIGHT}
                    step={LINE_HEIGHT_STEP}
                    value={lineHeight}
                    onChange={(e) => {
                      if (e.target.value.trim() === "") return;
                      onLineHeight(clampLineHeight(Number(e.target.value)));
                    }}
                  />
                  <span className={styles.scope}>倍（既定 {DEFAULT_LINE_HEIGHT}、段落の間隔も連動）</span>
                </span>
              </div>
            )}
            {partialRate != null && onPartialRate && (
              <div className={styles.field}>
                <div className={styles.fieldHead}>
                  <span className={styles.labelRow}>
                    <label className={styles.label} htmlFor="partial-rate">
                      認識途中の文字送り
                    </label>
                    <InfoTip label="文字送りの説明">
                      表示の演出だけで、確定の速さは変わりません。遅れすぎたら追いつきます。
                    </InfoTip>
                  </span>
                  <span className={styles.scope}>この PC</span>
                </div>
                <select
                  id="partial-rate"
                  className={styles.select}
                  value={partialRate}
                  onChange={(e) => onPartialRate(Number(e.target.value))}
                >
                  {PARTIAL_RATES.map((rate) => (
                    <option key={rate} value={rate}>
                      {rate === 0 ? "送らない（すぐ表示）" : `${rate} 文字/秒`}
                      {rate === DEFAULT_PARTIAL_RATE ? "（既定）" : ""}
                    </option>
                  ))}
                </select>
              </div>
            )}
                    {showSpeakers != null && onShowSpeakers && (
              <div className={styles.toggleRow}>
                <div className={styles.toggleText}>
                  <span className={styles.label}>本文に話者名を表示</span>
                  <span className={styles.scope}>この PC</span>
                </div>
                <Toggle
                  checked={showSpeakers}
                  label="本文に話者名を表示"
                  onChange={onShowSpeakers}
                />
              </div>
            )}
            {timelineZoom != null && onTimelineZoom && (
              <div className={styles.field}>
                <div className={styles.fieldHead}>
                  <span className={styles.labelRow}>
                    <label className={styles.label} htmlFor="timeline-zoom">
                      タイムラインの拡大率
                    </label>
                    <InfoTip label="拡大率の説明">
                      タイムラインの上で Ctrl+ホイール、Ctrl+= / Ctrl+- でも変えられます。
                    </InfoTip>
                  </span>
                  <span className={styles.scope}>この PC</span>
                </div>
                <select
                  id="timeline-zoom"
                  className={styles.select}
                  value={timelineZoom}
                  onChange={(e) => onTimelineZoom(Number(e.target.value))}
                >
                  {TIMELINE_ZOOM_PX_PER_SEC.map((px, index) => (
                    <option key={px} value={index}>
                      1 秒 {px}px
                    </option>
                  ))}
                </select>
              </div>
            )}
        </Section>

        <Section
          title="認識"
          icon={AudioLines}
          defaultOpen
          info={<span>線より上はこのプロジェクト、下はすべてのプロジェクトの既定です。</span>}
        >
          <div className={styles.field}>
            <div className={styles.fieldHead}>
              <span className={styles.labelRow}>
                <label
                  className={styles.label}
                  htmlFor="project-recognition-mode"
                >
                  認識モード
                </label>
                <InfoTip label="このプロジェクトの認識モードの説明">
                  このプロジェクトのライブ・ファイル認識で使います（.vdoc
                  に保存）。
                </InfoTip>
              </span>
              <span
                className={
                  settings.projectRecognitionMode
                    ? styles.scopeStrong
                    : styles.scope
                }
              >
                {settings.projectRecognitionMode ? "プロジェクト" : "共通既定"}
              </span>
            </div>
            <select
              id="project-recognition-mode"
              className={styles.select}
              value={settings.projectRecognitionMode ?? ""}
              onChange={(e) =>
                void onCommand({
                  type: "SetProjectRecognitionMode",
                  mode:
                    e.target.value === ""
                      ? null
                      : (e.target.value as RecognitionMode),
                })
              }
            >
              <option value="">アプリ共通に従う</option>
              {RECOGNITION_MODES.map(([mode, label]) => (
                <option key={mode} value={mode}>
                  {label}
                </option>
              ))}
            </select>
          </div>

          <div className={styles.field}>
            <div className={styles.fieldHead}>
              <span className={styles.labelRow}>
                <label className={styles.label} htmlFor="primary-language">
                  主言語
                </label>
                <InfoTip
                  label="主言語の説明"
                  tone={
                    settings.languages.some((l) => l.unavailable)
                      ? "warn"
                      : "info"
                  }
                >
                  <span>言語の判定が不確かな発話はこの言語で認識します。</span>
                  {settings.languages
                    .filter((l) => l.unavailable)
                    .map((l) => (
                      <span key={l.code}>
                        {l.label}: {l.unavailable}
                      </span>
                    ))}
                </InfoTip>
              </span>
              <span className={styles.scope}>共通既定</span>
            </div>
            <select
              id="primary-language"
              className={styles.select}
              value={settings.primaryLanguage}
              onChange={(e) =>
                void onCommand({
                  type: "SetRecognitionOptions",
                  mode: null,
                  primaryLanguage: e.target.value,
                })
              }
            >
              {settings.languages.map((l) => (
                <option
                  key={l.code}
                  value={l.code}
                  disabled={l.unavailable != null}
                >
                  {l.unavailable ? `${l.label}（選べません）` : l.label}
                </option>
              ))}
            </select>
          </div>
          {projectToggle(
            "english",
            "英語モデル",
            settings.projectEnglish,
            settings.effectiveEnglish,
            "englishModel",
            settings.englishUnavailable,
          )}
          {projectToggle(
            "normalize",
            "正文化",
            settings.projectNormalize,
            settings.effectiveNormalize,
            "normalization",
          )}

          <>
              <hr className={styles.divider} />
              <div className={styles.field}>
                <div className={styles.fieldHead}>
                  <span className={styles.labelRow}>
                    <label className={styles.label} htmlFor="recognition-mode">
                      既定の認識モード
                    </label>
                    <InfoTip label="認識モードの説明">
                      <span>
                        {RECOGNITION_MODE_HINTS[settings.recognitionMode]}
                      </span>
                      {settings.recognitionModeNote && (
                        <span>{settings.recognitionModeNote}</span>
                      )}
                    </InfoTip>
                  </span>
                  <span className={styles.scope}>共通既定</span>
                </div>
                <select
                  id="recognition-mode"
                  className={styles.select}
                  value={settings.recognitionMode}
                  onChange={(e) =>
                    void onCommand({
                      type: "SetRecognitionOptions",
                      mode: e.target.value as RecognitionMode,
                      primaryLanguage: null,
                    })
                  }
                >
                  {RECOGNITION_MODES.map(([value, label]) => (
                    <option key={value} value={value}>
                      {label}
                    </option>
                  ))}
                </select>
                {inputModeUsedText(settings.inputModeUsed) && (
                  <span className={styles.scope} data-testid="input-mode-used">
                    {inputModeUsedText(settings.inputModeUsed)}
                  </span>
                )}
              </div>

          </>
        </Section>

        <Section
          title="話者・辞書"
          icon={Users}
          defaultOpen={false}
          info={<span>線より下（ホットワード・用語の候補）はアプリ共通です。</span>}
        >
          {projectToggle(
            "speakers",
            "話者識別",
            settings.projectSpeakers,
            settings.effectiveSpeakers,
            "diarization",
          )}
          <div className={styles.field}>
            <div className={styles.fieldHead}>
              <label className={styles.label} htmlFor="known-speakers">
                既知話者候補
              </label>
              <span className={styles.scope}>
                {knownIds == null ? "共通既定" : "プロジェクト"}
              </span>
            </div>
            <select
              id="known-speakers"
              className={styles.select}
              value={knownIds == null ? "" : "limited"}
              onChange={(e) =>
                void onCommand({
                  type: "SetProjectKnownSpeakers",
                  profileIds:
                    e.target.value === ""
                      ? null
                      : activeProfiles.map((p) => p.id),
                })
              }
            >
              <option value="">限定しない</option>
              <option value="limited" disabled={activeProfiles.length === 0}>
                登録話者に限定
              </option>
            </select>
            {knownIds != null && (
              <div className={styles.chips}>
                {activeProfiles.map((profile) => {
                  const selected = knownIds.includes(profile.id);
                  return (
                    <button
                      key={profile.id}
                      type="button"
                      aria-pressed={selected}
                      className={[
                        styles.chip,
                        selected ? styles.chipOn : "",
                      ].join(" ")}
                      onClick={() => {
                        const next = selected
                          ? knownIds.filter((id) => id !== profile.id)
                          : [...knownIds, profile.id];
                        void onCommand({
                          type: "SetProjectKnownSpeakers",
                          profileIds: next,
                        }).then((result) => {
                          if (
                            result.status === "rejected" &&
                            result.code === "UnknownVoiceprint"
                          ) {
                            void onCommand({ type: "RefreshVoiceprints" });
                          }
                        });
                      }}
                    >
                      {profile.displayName}
                    </button>
                  );
                })}
                {settings.knownSpeakers
                  ?.filter((s) => !s.available)
                  .map((s) => (
                    <span key={s.id} className={styles.chipMissing}>
                      {s.name}（見つかりません）
                    </span>
                  ))}
              </div>
            )}
          </div>
          <div className={styles.field}>
            <div className={styles.fieldHead}>
              <span className={styles.labelRow}>
                <span className={styles.label}>追加辞書</span>
                {featureNote(features, "dictionaryLive") && (
                  <InfoTip
                    label="追加辞書の反映"
                    tone={
                      featureWarns(features, "dictionaryLive") ? "warn" : "info"
                    }
                  >
                    {featureNote(features, "dictionaryLive")}
                  </InfoTip>
                )}
              </span>
              <span className={styles.scopeStrong}>プロジェクト</span>
            </div>
            <div className={styles.valueBox}>
              {settings.projectDictionaries.length === 0
                ? "選んでいません"
                : settings.projectDictionaries
                    .map(
                      (d) =>
                        `${d.name}${d.available ? "" : "（見つかりません）"}`,
                    )
                    .join("、")}
            </div>
          </div>

          {onOpenLibrary && (
            <div className={styles.links}>
              <button
                type="button"
                className={styles.link}
                onClick={() => onOpenLibrary("voiceprints")}
              >
                話者ライブラリ
              </button>
              <button
                type="button"
                className={styles.link}
                onClick={() => onOpenLibrary("dictionaries")}
              >
                辞書ライブラリ
              </button>
            </div>
          )}
          <>
              <hr className={styles.divider} />
              <div className={styles.field}>
                <span className={styles.labelRow}>
                  <label className={styles.label} htmlFor="hotwords">
                    ホットワード
                  </label>
                  <InfoTip
                    label="ホットワードの反映"
                    tone={featureWarns(features, "hotwordsLive") ? "warn" : "info"}
                  >
                    <span>{applyLabel(settings.hotwordsApply)}</span>
                    {featureNote(features, "hotwordsLive") && (
                      <span>{featureNote(features, "hotwordsLive")}</span>
                    )}
                  </InfoTip>
                </span>
                <div className={styles.inline}>
                  <input
                    id="hotwords"
                    className={styles.input}
                    value={hotwordsValue}
                    placeholder="読点かカンマで区切る"
                    onChange={(e) => setHotwordsDraft(e.target.value)}
                  />
                  <Button
                    disabled={hotwordsDraft == null}
                    onClick={() => {
                      const terms = hotwordsValue
                        .split(/[,、]/)
                        .map((t) => t.trim())
                        .filter(Boolean);
                      void onCommand({ type: "SetHotwords", terms });
                      setHotwordsDraft(null);
                    }}
                  >
                    適用
                  </Button>
                </div>
                {settings.rejectedHotwords.length > 0 && (
                  <span className={styles.warn}>
                    使えなかった語: {settings.rejectedHotwords.join("、")}
                  </span>
                )}
              </div>

              <div className={styles.toggleRow}>
                <div className={styles.toggleText}>
                  <span className={styles.labelRow}>
                    <span className={styles.label}>用語の候補を出す</span>
                    {featureNote(features, "contextCorrection") && (
                      <InfoTip
                        label="用語の候補の状態"
                        tone={
                          featureWarns(features, "contextCorrection")
                            ? "warn"
                            : "info"
                        }
                      >
                        {featureNote(features, "contextCorrection")}
                      </InfoTip>
                    )}
                  </span>
                  <span className={styles.scope}>共通既定</span>
                </div>
                <Toggle
                  checked={settings.suggestTerms}
                  label="用語の候補を出す"
                  onChange={(value) => setApp({ suggestTerms: value })}
                />
              </div>

          </>
        </Section>

        <Section
          title="エンジン"
          icon={Cpu}
          defaultOpen={engineRows.some((r) => r.tone === "limited")}
          info={<span>線より下はすべてのプロジェクトの既定です。</span>}
        >
          <EngineDetails rows={engineRows} />
          <>
              <hr className={styles.divider} />
              {(
                [
                  ["english", "英語モデル", settings.english],
                  ["speakers", "話者識別", settings.speakers],
                  ["normalize", "正文化", settings.normalize],
                ] as const
              ).map(([key, label, value]) => (
                <div key={key} className={styles.toggleRow}>
                  <div className={styles.toggleText}>
                    <span className={styles.label}>{label}</span>
                    <span className={styles.scope}>共通既定</span>
                  </div>
                  <Toggle
                    checked={value}
                    label={`共通既定: ${label}`}
                    disabled={
                      key === "english" && Boolean(settings.englishUnavailable)
                    }
                    onChange={(v) => setApp({ [key]: v })}
                  />
                </div>
              ))}
              <p className={styles.note}>
                認識エンジン: {applyLabel(settings.engine)}
              </p>
          </>
        </Section>

        {extras}
      </div>
    </aside>
    </CardSections.Provider>
  );
}

/** 自動保存とバックアップの間隔（アプリ共通）。値はコアから届く。 */
function SaveSettings({
  backups,
  onCommand,
}: {
  backups: BackupsView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
}) {
  const savedInterval = backups?.intervalMinutes ?? 30;
  // 入力中の値。確定（フォーカスを外す・Enter）で送り、コアの値が変わったら追従する。
  const [intervalDraft, setIntervalDraft] = useState<string | null>(null);
  const shown = intervalDraft ?? String(savedInterval);
  const commitInterval = () => {
    const minutes = Number(shown);
    setIntervalDraft(null);
    if (shown.trim() === "" || !Number.isFinite(minutes) || minutes === savedInterval) return;
    void onCommand({ type: "SetBackupInterval", minutes });
  };
  if (!backups) {
    return <p className={styles.note}>プロジェクトを開くと変えられます。</p>;
  }
  return (
    <>
      <div className={styles.field}>
        <div className={styles.fieldHead}>
          <label className={styles.label} htmlFor="autosave-minutes">
            自動保存
          </label>
        </div>
        <select
          id="autosave-minutes"
          className={styles.select}
          value={backups.autosaveMinutes == null ? "" : String(backups.autosaveMinutes)}
          onChange={(e) => {
            const raw = e.target.value;
            void onCommand({
              type: "SetAutosaveInterval",
              minutes: raw === "" ? null : Number(raw),
            });
          }}
        >
          <option value="">しない（既定）</option>
          {Array.from({ length: 12 }, (_, i) => (i + 1) * 10).map((m) => (
            <option key={m} value={m}>
              {m} 分ごと
            </option>
          ))}
        </select>
        <span className={styles.scope}>保存先のあるプロジェクトだけ</span>
      </div>
      <div className={styles.field}>
        <div className={styles.fieldHead}>
          <label className={styles.label} htmlFor="backup-minutes">
            バックアップの間隔
          </label>
        </div>
        <span className={styles.gapRow}>
          <input
            id="backup-minutes"
            className={styles.input}
            type="number"
            min={10}
            step={10}
            value={shown}
            onChange={(e) => setIntervalDraft(e.target.value)}
            onBlur={commitInterval}
            onKeyDown={(e) => {
              if (e.key === "Enter") commitInterval();
            }}
          />
          <span className={styles.scope}>分（10 分以上）</span>
        </span>
      </div>
    </>
  );
}
