import { t } from "../locales/index.ts";
import { BACKUP_MINUTES } from "../app/steps.ts";
import { useShortcutKeys } from "../app/shortcutHints.tsx";
import { LIST_SEPARATOR } from "../app/dictionaryTerms.ts";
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
  ClipboardCopy,
  Headphones,
  ChevronRight,
  CircleHelp,
  Cpu,
  DatabaseBackup,
  Info,
  Keyboard,
  LayoutList,
  Mic,
  Monitor,
  Save,
  Users,
  X,
  type LucideIcon,
  FolderOpen,
} from "lucide-react";
import { createContext, Fragment, useContext, useState, type ReactNode } from "react";
import {
  BODY_SIZE_MAX,
  BODY_SIZE_MIN,
  DEFAULT_UI_PREFS,
  ICON_SIZES,
  DARK_THEMES,
  FONTS,
  LIGHT_THEMES,
  REWIND_CHOICES,
  SLOW_RATE_CHOICES,
  updateUiPrefs,
  useUiPrefs,
  type CopyTime,
  type FontId,
  type IconSize,
  type ThemeMode,
} from "../app/uiPrefs.ts";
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
import { HelpPanel } from "./HelpPanel.tsx";
import { Button } from "./Button.tsx";
import { InfoTip } from "./InfoTip.tsx";
import { EngineDetails } from "./EngineDetails.tsx";
import { IconButton } from "./IconButton.tsx";
import { PlayerChooser, QuickMenuEditor, SideMenuEditor } from "./MenuEditors.tsx";
import { Toggle } from "./Toggle.tsx";
import { inputModeUsedText } from "../app/inputModeUsed.ts";
import { formatDateTime } from "../app/format.ts";
import { TIMELINE_ZOOM_PX_PER_SEC } from "../app/timelineView.ts";
import type { Backend } from "../backend/index.ts";
import { InputDevicePanel } from "./InputDevicePanel.tsx";
import type { SettingsPathKind } from "../app/pathKinds.ts";
import { exportDisplaySettings } from "../app/displayPrefs.ts";
import { ShortcutSettings } from "./ShortcutSettings.tsx";
import styles from "./AsrSettingsPane.module.css";

const RECOGNITION_MODES: [RecognitionMode, string][] = [
  ["auto", t("asrSettingsPane.recognitionModesAuto")],
  ["mix", t("asrSettingsPane.recognitionModesMix")],
  ["separate", t("asrSettingsPane.recognitionModesSeparate")],
];

const RECOGNITION_MODE_HINTS: Record<RecognitionMode, string> = {
  auto: t("asrSettingsPane.recognitionModeHintsAuto"),
  mix: t("asrSettingsPane.recognitionModeHintsMix"),
  separate:
    t("asrSettingsPane.recognitionModeHintsSeparate"),
};

export interface AsrSettingsPaneProps {
  settings: AsrSettingsView | null;
  features: FeatureEntry[];
  voiceprints?: VoiceprintLibraryView | null;
  /** エンジンの状態（UX-14）。 */
  status?: StatusView | null;
  /** 文字送りの速さ（途中の文字と確定した本文。この PC の表示の好み, UX-15）。 */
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
  askPath?: (kind: SettingsPathKind) => Promise<string | null>;
  onCommand: (command: Command) => Promise<CommandResult>;
  onCollapse?: () => void;
  /** 画面いっぱいに置く（ワークスペースの設定）。左に分類、右に 1 列の設定。閉じるボタンを出さない。 */
  page?: boolean;
  /** 話者・辞書のライブラリを開く。 */
  onOpenLibrary?: (tab: "voiceprints" | "dictionaries") => void;
  /** 編集中のプロジェクトの名前（「〇〇のみ」の分類の見出し）。 */
  projectName?: string | null;
}

/** 機能の状態。使えるときは何も出さない。 */
function featureNote(features: FeatureEntry[], key: FeatureKey): string | null {
  const entry = features.find((f) => f.key === key);
  if (!entry) return null;
  switch (entry.state.kind) {
    case "available":
      return null;
    case "experimental":
      return t("asrSettingsPane.featureNoteExperimental");
    case "modelDependent":
      return t("asrSettingsPane.featureNoteModelDependent");
    case "unverified":
      return t("asrSettingsPane.featureNoteUnverified");
    case "unavailable":
      return t("asrSettingsPane.featureNoteUnavailable", { reason: entry.state.reason });
  }
}

/** 使えないときだけ警告色にする。試験的・モデル依存は説明。 */
function featureWarns(features: FeatureEntry[], key: FeatureKey): boolean {
  return features.find((f) => f.key === key)?.state.kind === "unavailable";
}

function applyLabel(apply: AsrSettingsView["engine"]): string {
  switch (apply.kind) {
    case "applied":
      return t("asrSettingsPane.applyLabelApplied");
    case "waitingForIdle":
      return t("asrSettingsPane.applyLabelWaitingForIdle");
    case "applying":
      return t("asrSettingsPane.applyLabelApplying");
    case "failed":
      return t("asrSettingsPane.applyLabelFailed", { reason: apply.reason });
  }
}

type ProjectSetting = "normalize" | "english" | "speakers";

/** 設定の効く範囲の大分類（左の一覧と「すべて表示」の見出し）。設定はどれもユーザーの領域に保存する。 */
type SettingScope = "all" | "project";

/** 編集中のプロジェクトの名前（「〇〇のみ」の見出しに使う）。 */
const ProjectNameContext = createContext<string | null>(null);

function projectLabel(name: string | null): string {
  return name ? t("asrSettingsPane.scopeNamedProject", { replace: name.replace(/\.vdoc$/i, "") }) : t("asrSettingsPane.scopeOpenProject");
}

function scopeTitle(scope: SettingScope, projectName: string | null): string {
  return scope === "all" ? t("asrSettingsPane.scopeTitle") : projectLabel(projectName);
}

const SCOPE_SUMMARY: Record<SettingScope, string> = {
  all: t("asrSettingsPane.scopeSummaryAll"),
  project: t("asrSettingsPane.scopeSummaryProject"),
};

const SCOPE_DESC: Record<SettingScope, string> = {
  all: t("asrSettingsPane.scopeDescAll"),
  project: t("asrSettingsPane.scopeDescProject"),
};

/** 大分類の見出し（「すべて表示」と歯車のパネルで出す。分類を選んでいるときは出さない）。 */
function ScopeHeading({ scope }: { scope: SettingScope }) {
  const view = useContext(PageView);
  const projectName = useContext(ProjectNameContext);
  if (view.page && view.category !== "all") return null;
  const title = scopeTitle(scope, projectName);
  return (
    <div className={styles.scopeHeading}>
      <h2 className={styles.scopeTitle}>{title}</h2>
      <span className={styles.scopeSummary}>{SCOPE_SUMMARY[scope]}</span>
      <InfoTip label={t("asrSettingsPane.scopeHeadingLabel", { title })}>{SCOPE_DESC[scope]}</InfoTip>
    </div>
  );
}

/**
 * 設定の 1 行。左にラベル・範囲・補足、右に操作。
 * 幅が足りないとき（歯車のパネル）は操作を下に回す。
 */
function Row({
  label,
  htmlFor,
  tip,
  desc,
  control,
  below,
  testId,
}: {
  label: string;
  /** ラベルを結びつける操作の id。 */
  htmlFor?: string;
  /** ラベルの横の i（状態・注意など）。 */
  tip?: ReactNode;
  /** ラベルの下の補足（1 行程度）。 */
  desc?: ReactNode;
  control?: ReactNode;
  /** 行の下に全幅で置くもの（候補のチップ・警告など）。 */
  below?: ReactNode;
  testId?: string;
}) {
  return (
    <div className={styles.row} data-testid={testId}>
      <div className={styles.rowText}>
        <span className={styles.rowLabel}>
          {htmlFor ? (
            <label className={styles.label} htmlFor={htmlFor}>
              {label}
            </label>
          ) : (
            <span className={styles.label}>{label}</span>
          )}
          {tip}
        </span>
        {desc && <span className={styles.desc}>{desc}</span>}
      </div>
      {control && <div className={styles.rowControl}>{control}</div>}
      {below && <div className={styles.rowBelow}>{below}</div>}
    </div>
  );
}

/** 効く範囲がまぎらわしい組の補足（見出しの下に常に出す）。 */
const GROUP_NOTES: Record<string, string> = {
  全プロジェクト共通の既定: t("asrSettingsPane.groupNotes"),
};

/** 節の中のまとまりの見出し（「このプロジェクト」「すべてのプロジェクトの既定」）。 */
function Group({
  title,
  appliesTo,
  children,
}: {
  title: string;
  /** この組の設定が効く出力（形式の名前）。出すと見出しの下に「効く出力」を並べる。 */
  appliesTo?: string[];
  children: ReactNode;
}) {
  return (
    <div className={styles.group} role="group" aria-label={title}>
      <h3 className={styles.groupTitle}>{title}</h3>
      {GROUP_NOTES[title] && <p className={styles.groupNote}>{GROUP_NOTES[title]}</p>}
      {appliesTo && (
        <p className={styles.appliesTo}>
          <span className={styles.appliesLabel}>{t("asrSettingsPane.group")}</span>
          {appliesTo.map((name) => (
            <span key={name} className={styles.formatChip}>
              {name}
            </span>
          ))}
        </p>
      )}
      {children}
    </div>
  );
}

/** テーマのカタログ（色見本つきのラジオ）。 */
function ThemePicker<T extends string>({
  name,
  value,
  themes,
  onChange,
}: {
  name: string;
  value: T;
  themes: { id: T; label: string; desc: string; swatch: [string, string, string] }[];
  onChange: (id: T) => void;
}) {
  return (
    <div className={styles.themeGrid} role="radiogroup" aria-label={name}>
      {themes.map((theme) => (
        <label
          key={theme.id}
          className={[styles.themeCard, theme.id === value ? styles.themeOn : ""].join(" ")}
          title={theme.desc}
        >
          <input
            type="radio"
            name={name}
            className={styles.themeRadio}
            checked={theme.id === value}
            onChange={() => onChange(theme.id)}
          />
          <span
            className={styles.swatch}
            style={{ background: theme.swatch[0], color: theme.swatch[1] }}
            aria-hidden="true"
          >
            {t("asrSettingsPane.themePicker")}<span className={styles.swatchAccent} style={{ background: theme.swatch[2] }} />
          </span>
          <span className={styles.themeLabel}>{theme.label}</span>
        </label>
      ))}
    </div>
  );
}

function FontSelect({ id, value, onChange }: { id: string; value: FontId; onChange: (id: FontId) => void }) {
  return (
    <select
      id={id}
      className={styles.select}
      value={value}
      onChange={(e) => onChange(e.target.value as FontId)}
    >
      {FONTS.map((font) => (
        <option key={font.id} value={font.id} style={{ fontFamily: font.stack }}>
          {font.label}
        </option>
      ))}
    </select>
  );
}

/** この PC の表示・操作の好み（テーマ・フォント・聞き直し・コピー・字幕）。 */
function PrefSections({ displayRows }: { displayRows: ReactNode }) {
  const slowKeys = useShortcutKeys("slowPlayback");
  const prefs = useUiPrefs();
  return (
    <>
      <Section category="display" defaultOpen>
        <Group title={t("asrSettingsPane.themeTitle")}>
        <Row
          label={t("asrSettingsPane.brightness")}
          htmlFor="theme-mode"
          desc={t("asrSettingsPane.brightnessDesc")}
          control={
            <select
              id="theme-mode"
              className={styles.select}
              value={prefs.themeMode}
              onChange={(e) => updateUiPrefs({ themeMode: e.target.value as ThemeMode })}
            >
              <option value="system">{t("asrSettingsPane.brightnessSystem")}</option>
              <option value="light">{t("asrSettingsPane.brightnessLight")}</option>
              <option value="dark">{t("asrSettingsPane.brightnessDark")}</option>
            </select>
          }
        />
        <Row
          label={t("asrSettingsPane.lightTheme")}
          below={
            <ThemePicker
              name={t("asrSettingsPane.lightTheme")}
              value={prefs.lightTheme}
              themes={LIGHT_THEMES}
              onChange={(lightTheme) => updateUiPrefs({ lightTheme })}
            />
          }
        />
        <Row
          label={t("asrSettingsPane.darkTheme")}
          below={
            <ThemePicker
              name={t("asrSettingsPane.darkTheme")}
              value={prefs.darkTheme}
              themes={DARK_THEMES}
              onChange={(darkTheme) => updateUiPrefs({ darkTheme })}
            />
          }
        />
        <Row
          label={t("asrSettingsPane.bodyFont")}
          htmlFor="body-font"
          desc={t("asrSettingsPane.bodyFontDesc")}
          control={
            <FontSelect id="body-font" value={prefs.bodyFont} onChange={(bodyFont) => updateUiPrefs({ bodyFont })} />
          }
        />
        <Row
          label={t("asrSettingsPane.bodySize")}
          htmlFor="body-size"
          desc={t("asrSettingsPane.bodySizeDesc", { size: DEFAULT_UI_PREFS.bodySize })}
          control={
            <span className={styles.unitInput}>
              <input
                id="body-size"
                className={styles.number}
                type="number"
                min={BODY_SIZE_MIN}
                max={BODY_SIZE_MAX}
                step={1}
                value={prefs.bodySize}
                onChange={(e) => {
                  if (e.target.value.trim() === "") return;
                  updateUiPrefs({ bodySize: Number(e.target.value) });
                }}
              />
              <span className={styles.unit}>px</span>
            </span>
          }
        />
        <Row
          label={t("asrSettingsPane.iconSize")}
          htmlFor="button-size"
          desc={t("asrSettingsPane.iconSizeDesc")}
          control={
            <select
              id="button-size"
              className={styles.select}
              value={prefs.buttonSize}
              onChange={(e) => updateUiPrefs({ buttonSize: e.target.value as IconSize })}
            >
              {ICON_SIZES.map((size) => (
                <option key={size.id} value={size.id}>
                  {size.label}
                </option>
              ))}
            </select>
          }
        />
        <Row
          label={t("asrSettingsPane.uiFont")}
          htmlFor="ui-font"
          desc={t("asrSettingsPane.uiFontDesc")}
          control={<FontSelect id="ui-font" value={prefs.uiFont} onChange={(uiFont) => updateUiPrefs({ uiFont })} />}
        />
        </Group>
        <Group title={t("asrSettingsPane.menusTitle")}>
          <Row
            label={t("asrSettingsPane.quickMenu")}
            desc={t("asrSettingsPane.quickMenuDesc")}
            below={<QuickMenuEditor />}
          />
          <Row
            label={t("common.sideMenu")}
            desc={t("asrSettingsPane.sideMenuDesc")}
            below={<SideMenuEditor />}
          />
          <Row label={t("asrSettingsPane.playbackBar")} desc={t("asrSettingsPane.playbackBarDesc")} below={<PlayerChooser />} />
        </Group>
        <Group title={t("asrSettingsPane.transcriptTitle")}>{displayRows}</Group>
      </Section>

      <Section category="editing" defaultOpen={false}>
        <Row
          label={t("asrSettingsPane.pauseOnType")}
          desc={t("asrSettingsPane.pauseOnTypeDesc")}
          control={
            <Toggle
              checked={prefs.assist.pauseOnTyping}
              label={t("asrSettingsPane.pauseOnType")}
              onChange={(pauseOnTyping) => updateUiPrefs({ assist: { pauseOnTyping } })}
            />
          }
        />
        <Row
          label={t("asrSettingsPane.rewind")}
          htmlFor="assist-rewind"
          desc={t("asrSettingsPane.rewindDesc")}
          control={
            <select
              id="assist-rewind"
              className={styles.select}
              value={prefs.assist.rewindSec}
              onChange={(e) => updateUiPrefs({ assist: { rewindSec: Number(e.target.value) } })}
            >
              {REWIND_CHOICES.map((sec) => (
                <option key={sec} value={sec}>
                  {sec === 0 ? t("asrSettingsPane.rewindNone") : t("asrSettingsPane.rewindSeconds", { sec })}
                </option>
              ))}
            </select>
          }
        />
        <Row
          label={t("asrSettingsPane.slowRate")}
          htmlFor="assist-slow"
          desc={t("asrSettingsPane.slowRateDesc", { keys: slowKeys })}
          control={
            <select
              id="assist-slow"
              className={styles.select}
              value={prefs.assist.slowRate}
              onChange={(e) => updateUiPrefs({ assist: { slowRate: Number(e.target.value) } })}
            >
              {SLOW_RATE_CHOICES.map((rate) => (
                <option key={rate} value={rate}>
                  {rate.toFixed(2)}×
                </option>
              ))}
            </select>
          }
        />
      </Section>

      <Section category="output" defaultOpen={false}>
        <Group title={t("asrSettingsPane.formatsTitle")}>
          <table className={styles.formatMap}>
            <thead>
              <tr>
                <th scope="col">{t("asrSettingsPane.formatsOutput")}</th>
                <th scope="col">{t("asrSettingsPane.formatsSetting")}</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <th scope="row">{t("asrSettingsPane.formatsCopy")}</th>
                <td>{t("asrSettingsPane.formatsCopySetting")}</td>
              </tr>
              <tr>
                <th scope="row">{t("asrSettingsPane.formatsDocuments")}</th>
                <td>{t("asrSettingsPane.formatsDocumentsSetting")}</td>
              </tr>
              <tr>
                <th scope="row">{t("asrSettingsPane.formatsSubtitles")}</th>
                <td>{t("asrSettingsPane.formatsSubtitlesSetting")}</td>
              </tr>
              <tr>
                <th scope="row">{t("asrSettingsPane.formatsCsvAudio")}</th>
                <td>{t("asrSettingsPane.formatsNoSetting")}</td>
              </tr>
            </tbody>
          </table>
        </Group>
        <Group title={t("asrSettingsPane.copyTitle")} appliesTo={[t("asrSettingsPane.clipboard")]}>
          <Row
            label={t("asrSettingsPane.speakerNames")}
            desc={t("asrSettingsPane.speakerNamesDesc")}
            control={
              <Toggle
                checked={prefs.copy.speaker}
                label={t("asrSettingsPane.copySpeakerNames")}
                onChange={(speaker) => updateUiPrefs({ copy: { speaker } })}
              />
            }
          />
          <Row
            label={t("asrSettingsPane.time")}
            htmlFor="copy-time"
            control={
              <select
                id="copy-time"
                className={styles.select}
                value={prefs.copy.time}
                onChange={(e) => updateUiPrefs({ copy: { time: e.target.value as CopyTime } })}
              >
                <option value="none">{t("asrSettingsPane.timeNone")}</option>
                <option value="start">{t("asrSettingsPane.timeStart")}</option>
                <option value="range">{t("asrSettingsPane.timeRange")}</option>
              </select>
            }
          />
          <Row
            label={t("asrSettingsPane.mergeSameSpeaker")}
            desc={t("asrSettingsPane.mergeSameSpeakerDesc")}
            control={
              <Toggle
                checked={prefs.copy.joinSpeaker}
                label={t("asrSettingsPane.mergeSameSpeaker")}
                onChange={(joinSpeaker) => updateUiPrefs({ copy: { joinSpeaker } })}
              />
            }
          />
          <Row
            label={t("asrSettingsPane.blankLine")}
            desc={t("asrSettingsPane.blankLineDesc")}
            control={
              <Toggle
                checked={prefs.copy.paragraphGap}
                label={t("asrSettingsPane.blankLine")}
                onChange={(paragraphGap) => updateUiPrefs({ copy: { paragraphGap } })}
              />
            }
          />
          <Row
            label={t("asrSettingsPane.includeNotes")}
            desc={t("asrSettingsPane.includeNotesDesc")}
            control={
              <Toggle
                checked={prefs.copy.notes}
                label={t("asrSettingsPane.copyIncludeNotes")}
                onChange={(notes) => updateUiPrefs({ copy: { notes } })}
              />
            }
          />
        </Group>
        <Group title={t("asrSettingsPane.subtitlesTitle")} appliesTo={[t("asrSettingsPane.subtitlesSrt"), t("asrSettingsPane.subtitlesVtt")]}>
          <Row
            label={t("asrSettingsPane.lineChars")}
            htmlFor="sub-chars"
            desc={t("asrSettingsPane.lineCharsDesc")}
            control={
              <span className={styles.unitInput}>
                <input
                  id="sub-chars"
                  className={styles.number}
                  type="number"
                  min={0}
                  max={80}
                  value={prefs.subtitle.maxChars}
                  onChange={(e) => {
                    if (e.target.value.trim() === "") return;
                    updateUiPrefs({ subtitle: { maxChars: Number(e.target.value) } });
                  }}
                />
                <span className={styles.unit}>{t("asrSettingsPane.unitChars")}</span>
              </span>
            }
          />
          <Row
            label={t("asrSettingsPane.subtitleLines")}
            htmlFor="sub-lines"
            control={
              <select
                id="sub-lines"
                className={styles.select}
                value={prefs.subtitle.maxLines}
                onChange={(e) => updateUiPrefs({ subtitle: { maxLines: Number(e.target.value) } })}
              >
                <option value={1}>{t("asrSettingsPane.oneLine")}</option>
                <option value={2}>{t("asrSettingsPane.twoLines")}</option>
                <option value={3}>{t("asrSettingsPane.threeLines")}</option>
              </select>
            }
          />
          <Row
            label={t("asrSettingsPane.subtitleSeconds")}
            htmlFor="sub-seconds"
            desc={t("asrSettingsPane.subtitleSecondsDesc")}
            control={
              <span className={styles.unitInput}>
                <input
                  id="sub-seconds"
                  className={styles.number}
                  type="number"
                  min={0}
                  max={30}
                  step={0.5}
                  value={prefs.subtitle.maxSeconds}
                  onChange={(e) => {
                    if (e.target.value.trim() === "") return;
                    updateUiPrefs({ subtitle: { maxSeconds: Number(e.target.value) } });
                  }}
                />
                <span className={styles.unit}>{t("asrSettingsPane.unitSeconds")}</span>
              </span>
            }
          />
        </Group>
      </Section>
    </>
  );
}

/** 変更履歴の設定（編集者名・記録する）。 */
function ChangeHistorySettings({
  settings,
  onCommand,
}: {
  settings: AsrSettingsView;
  onCommand: (command: Command) => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const value = draft ?? settings.editorName;
  const commit = () => {
    if (draft === null) return;
    const next = draft.trim();
    setDraft(null);
    if (next === settings.editorName) return;
    onCommand({ type: "SetChangeHistorySettings", editorName: next, recordChanges: null });
  };
  return (
    <Group title={t("asrSettingsPane.changeHistorySettingsTitle")}>
      <Row
        label={t("asrSettingsPane.editorName")}
        htmlFor="history-editor-name"
        desc={t("asrSettingsPane.editorNameDesc", { defaultEditorName: settings.defaultEditorName })}
        control={
          <input
            id="history-editor-name"
            className={styles.select}
            type="text"
            maxLength={100}
            value={value}
            placeholder={settings.defaultEditorName}
            onChange={(e) => setDraft(e.target.value)}
            onBlur={commit}
            onKeyDown={(e) => {
              if (e.key === "Enter") commit();
              if (e.key === "Escape") {
                e.stopPropagation();
                setDraft(null);
              }
            }}
          />
        }
      />
      <Row
        label={t("asrSettingsPane.recordHistory")}
        desc={t("asrSettingsPane.recordHistoryDesc")}
        control={
          <Toggle
            checked={settings.recordChanges}
            label={t("asrSettingsPane.recordHistory")}
            onChange={(recordChanges) =>
              onCommand({ type: "SetChangeHistorySettings", editorName: null, recordChanges })
            }
          />
        }
      />
    </Group>
  );
}

/**
 * ファイルへの書き出しと取り込みの行（設定・キーの割り当て）。
 * 右下の知らせは設定のパネルに隠れるので、結果はこの行の下にも出す。
 */
function FileTransferRow({
  label,
  desc,
  kinds,
  commands,
  replaces = 0,
  askPath,
  onCommand,
}: {
  label: string;
  desc: string;
  /** 書き出し・取り込みで選ぶファイルの種類。 */
  kinds: [SettingsPathKind, SettingsPathKind];
  /** 書き出し・取り込みのコマンド。 */
  commands: ["ExportSettings", "ImportSettings"] | ["ExportKeyBindings", "ImportKeyBindings"];
  /** 取り込むと置き換わる、今の変更の数（あれば確かめる）。 */
  replaces?: number;
  askPath: AsrSettingsPaneProps["askPath"];
  onCommand: AsrSettingsPaneProps["onCommand"];
}) {
  /** 取り込むファイル（置き換えてよいか確かめている）。 */
  const [pending, setPending] = useState<string | null>(null);
  const [result, setResult] = useState<{ message: string; failed: boolean } | null>(null);
  const run = async (type: (typeof commands)[number], path: string, done: string) => {
    setPending(null);
    const answer = await onCommand(
      type === "ExportSettings" ? { type, path, display: exportDisplaySettings() } : { type, path },
    );
    setResult(
      answer.status === "rejected"
        ? { message: answer.message, failed: true }
        : { message: done, failed: false },
    );
  };
  const pick = async (kind: SettingsPathKind) => {
    setPending(null);
    setResult(null);
    return askPath?.(kind);
  };
  return (
    <Row
      label={label}
      desc={desc}
      control={
        <div className={styles.buttons}>
          <Button
            disabled={!askPath}
            onClick={() =>
              void pick(kinds[0]).then((path) => {
                if (path) void run(commands[0], path, t("asrSettingsPane.exportedTo", { path }));
              })
            }
          >
            {t("asrSettingsPane.exportButton")}
          </Button>
          <Button
            disabled={!askPath}
            onClick={() =>
              void pick(kinds[1]).then((path) => {
                if (!path) return;
                if (replaces > 0) setPending(path);
                else void run(commands[1], path, t("asrSettingsPane.imported"));
              })
            }
          >
            {t("asrSettingsPane.importButton")}
          </Button>
        </div>
      }
      below={
        pending ? (
          <div className={styles.confirm} role="alert">
            <span>{t("asrSettingsPane.importReplaces", { replaces })}</span>
            <Button
              variant="primary"
              autoFocus
              onClick={() => void run(commands[1], pending, t("asrSettingsPane.imported"))}
            >
              {t("asrSettingsPane.importReplace")}
            </Button>
            <Button onClick={() => setPending(null)}>{t("common.stop")}</Button>
          </div>
        ) : (
          result && (
            <span
              className={[styles.desc, result.failed ? styles.failed : ""].join(" ")}
              role={result.failed ? "alert" : "status"}
            >
              {result.message}
            </span>
          )
        )
      }
    />
  );
}

/** 設定の分類（ワークスペースの設定の左の一覧）。 */
type Category =
  | "all"
  | "display"
  | "editing"
  | "output"
  | "recognition"
  | "speakers"
  | "engine"
  | "input"
  | "save"
  | "keys"
  | "data"
  | "help"
  | "about"
  | "project";

const CATEGORIES: {
  key: Category;
  title: string;
  icon: LucideIcon;
  /** 大分類（無いものは一覧の端に置く）。 */
  scope?: SettingScope;
}[] = [
  { key: "all", title: t("asrSettingsPane.allTitle"), icon: LayoutList },
  { key: "project", title: t("asrSettingsPane.projectTitle"), icon: FolderOpen, scope: "project" },
  { key: "display", title: t("asrSettingsPane.displayTitle"), icon: Monitor, scope: "all" },
  { key: "editing", title: t("asrSettingsPane.editingTitle"), icon: Headphones, scope: "all" },
  { key: "output", title: t("asrSettingsPane.outputTitle"), icon: ClipboardCopy, scope: "all" },
  { key: "input", title: t("asrSettingsPane.inputTitle"), icon: Mic, scope: "all" },
  { key: "recognition", title: t("asrSettingsPane.recognitionTitle"), icon: AudioLines, scope: "all" },
  { key: "speakers", title: t("asrSettingsPane.speakersTitle"), icon: Users, scope: "all" },
  { key: "save", title: t("asrSettingsPane.saveTitle"), icon: Save, scope: "all" },
  { key: "keys", title: t("asrSettingsPane.keysTitle"), icon: Keyboard, scope: "all" },
  { key: "data", title: t("asrSettingsPane.dataTitle"), icon: DatabaseBackup, scope: "all" },
  { key: "help", title: t("asrSettingsPane.helpTitle"), icon: CircleHelp },
  { key: "engine", title: t("asrSettingsPane.engineTitle"), icon: Cpu },
  { key: "about", title: t("asrSettingsPane.aboutTitle"), icon: Info },
];

const CATEGORY_KEY = "desktop-asr.settingsCategory";
function loadCategory(): Category {
  const raw = loadPref(CATEGORY_KEY);
  if (raw === "appearance") return "display";
  if (raw === "history") return "save";
  return CATEGORIES.some((c) => c.key === raw) ? (raw as Category) : "all";
}

/** 画面いっぱいの設定（ワークスペース）では節を開閉しないカードにし、選んだ分類だけ出す。 */
const PageView = createContext<{ page: boolean; category: Category }>({
  page: false,
  category: "all",
});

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
  category,
  defaultOpen,
  info,
  children,
}: {
  category: Exclude<Category, "all">;
  /** 歯車のパネルで最初に開いておくか（開け閉めはこの PC に覚える）。 */
  defaultOpen: boolean;
  /** 見出しの横の補足。 */
  info?: ReactNode;
  children: ReactNode;
}) {
  const view = useContext(PageView);
  const { title, icon: Icon, scope } = CATEGORIES.find((c) => c.key === category)!;
  const projectName = useContext(ProjectNameContext);
  const [open, setOpenState] = useState(() => loadSectionOpen(title, defaultOpen));
  const setOpen = (next: boolean) => {
    setOpenState(next);
    saveSectionOpen(title, next);
  };
  if (view.page) {
    if (view.category !== "all" && view.category !== category) return null;
    return (
      <section className={styles.card} aria-label={title} id={`settings-${category}`}>
        <h2 className={styles.cardTitle}>
          <Icon size={18} aria-hidden="true" className={styles.cardIcon} />
          {title}
          {info && <InfoTip label={t("asrSettingsPane.sectionLabel", { title })}>{info}</InfoTip>}
          {scope && <span className={styles.cardScope}>{scopeTitle(scope, projectName)}</span>}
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
        </button>
        {info && (
          <span className={styles.sectionInfo}>
            <InfoTip label={t("asrSettingsPane.sectionLabel", { title })}>{info}</InfoTip>
          </span>
        )}
      </div>
      {open && <div className={styles.sectionBody}>{children}</div>}
    </section>
  );
}

/** ワークスペースの設定の左の分類。押すとその節だけを右に出す。 */
function CategoryNav({
  active,
  onSelect,
  hasAbout,
}: {
  active: Category;
  onSelect: (category: Category) => void;
  hasAbout: boolean;
}) {
  const projectName = useContext(ProjectNameContext);
  return (
    <nav className={styles.catNav} aria-label={t("asrSettingsPane.categories")}>
      <ul className={styles.catList}>
        {CATEGORIES.filter((c) => c.key !== "about" || hasAbout).map(
          ({ key, title, icon: Icon, scope }, index, list) => {
            const prev = list[index - 1];
            const group =
              scope && prev?.scope !== scope ? scopeTitle(scope, projectName) : null;
            const tail = !scope && key !== "all";
            return (
              <Fragment key={key}>
                {group && (
                  <li className={styles.catGroup} aria-hidden="true">
                    {group}
                  </li>
                )}
                <li
                  className={
                    key === "all" ? styles.catAll : tail ? styles.catTail : undefined
                  }
                >
                  <button
                    type="button"
                    className={[styles.catItem, active === key ? styles.catActive : ""]
                      .filter(Boolean)
                      .join(" ")}
                    aria-current={active === key ? "page" : undefined}
                    aria-label={scope ? t("asrSettingsPane.categoryScope", { title, scope: scopeTitle(scope, projectName) }) : undefined}
                    onClick={() => onSelect(key)}
                  >
                    <Icon size={16} aria-hidden="true" />
                    <span>{title}</span>
                  </button>
                </li>
              </Fragment>
            );
          },
        )}
      </ul>
    </nav>
  );
}

/**
 * 設定のパネル（歯車, APP-15・§16.20.3）とワークスペースの設定（APP-14）。
 * 節は「表示・編集・書き出し・録音の入力・認識・話者と辞書・保存・キー・データ」（よく触る表示を先頭に、
 * 見るだけのエンジンの状態は終わりに）。
 * 各項目は 1 行（左にラベルと補足、右に操作）。分類は効く範囲で「〈プロジェクト名〉のみ」「全プロジェクト共通」の大分類にまとめる。
 * プロジェクトで上書きできる項目は、節の中で「このプロジェクト」と「すべてのプロジェクトの既定」に分けて並べる。
 */
/** 編集画面で設定を開く前に、「表示」の節を開いておく。 */
export function openDisplaySection() {
  saveSectionOpen(CATEGORIES.find((c) => c.key === "display")!.title, true);
}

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
  projectName = null,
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
  const zoomKeys = useShortcutKeys("zoomIn", "zoomOut");
  const closeHint = t("asrSettingsPane.closeHint");
  const [hotwordsDraft, setHotwordsDraft] = useState<string | null>(null);
  const [category, setCategoryState] = useState<Category>(loadCategory);
  const hasAbout = Boolean(backend?.appInfo);
  const shownCategory = category === "about" && !hasAbout ? "all" : category;
  const setCategory = (next: Category) => {
    setCategoryState(next);
    savePref(CATEGORY_KEY, next);
  };

  const header = (
    <div className={styles.header}>
      <h2 className={styles.title}>
        {t("common.settings")}
        <InfoTip label={t("asrSettingsPane.headerLabel")}>
          <span>{t("asrSettingsPane.autoSaveHint")}</span>
          <span>{t("asrSettingsPane.asrApplyHint")}</span>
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

  const frame = (content: ReactNode) => (
    <ProjectNameContext.Provider value={projectName}>
    <PageView.Provider value={{ page, category: shownCategory }}>
      <aside className={paneClass} aria-label={t("common.settings")}>
        {page ? (
          <div className={styles.split}>
            <CategoryNav
              active={shownCategory}
              onSelect={setCategory}
              hasAbout={hasAbout}
            />
            <div className={styles.content}>{content}</div>
          </div>
        ) : (
          <>
            {header}
            <div className={styles.body}>{content}</div>
          </>
        )}
      </aside>
    </PageView.Provider>
    </ProjectNameContext.Provider>
  );

  // 表示の節の後半（本文とタイムライン）。値は親から届く。
  const displayRows = (
    <>
      {lineHeight != null && onLineHeight && (
        <Row
          label={t("asrSettingsPane.lineHeight")}
          htmlFor="line-height"
          desc={t("asrSettingsPane.lineHeightDesc", { defaultLineHeight: DEFAULT_LINE_HEIGHT })}
          control={
            <span className={styles.unitInput}>
              <input
                id="line-height"
                className={styles.number}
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
              <span className={styles.unit}>{t("asrSettingsPane.unitTimes")}</span>
            </span>
          }
        />
      )}
      {settings && (
        <Row
          label={t("asrSettingsPane.partialText")}
          desc={t("asrSettingsPane.partialTextDesc")}
          control={
            <Toggle
              checked={settings.livePartials}
              label={t("asrSettingsPane.partialText")}
              onChange={(enabled) => void onCommand({ type: "SetLivePartials", enabled })}
            />
          }
        />
      )}
      {partialRate != null && onPartialRate && (
        <Row
          label={t("asrSettingsPane.typewriter")}
          htmlFor="partial-rate"
          desc={t("asrSettingsPane.typewriterDesc")}
          control={
            <select
              id="partial-rate"
              className={styles.select}
              value={partialRate}
              onChange={(e) => onPartialRate(Number(e.target.value))}
            >
              {PARTIAL_RATES.map((rate) => (
                <option key={rate} value={rate}>
                  {rate === 0 ? t("asrSettingsPane.typewriterOff") : t("asrSettingsPane.typewriterRate", { rate })}
                  {rate === DEFAULT_PARTIAL_RATE ? t("asrSettingsPane.defaultSuffix") : ""}
                </option>
              ))}
            </select>
          }
        />
      )}
      {showSpeakers != null && onShowSpeakers && (
        <Row
          label={t("asrSettingsPane.showSpeakerNames")}
          desc={t("asrSettingsPane.showSpeakerNamesDesc")}
          control={
            <Toggle
              checked={showSpeakers}
              label={t("asrSettingsPane.showSpeakerNames")}
              onChange={onShowSpeakers}
            />
          }
        />
      )}
      {timelineZoom != null && onTimelineZoom && (
        <Row
          label={t("asrSettingsPane.timelineZoom")}
          htmlFor="timeline-zoom"
          desc={t("asrSettingsPane.timelineZoomDesc", { keys: zoomKeys })}
          control={
            <select
              id="timeline-zoom"
              className={styles.select}
              value={timelineZoom}
              onChange={(e) => onTimelineZoom(Number(e.target.value))}
            >
              {TIMELINE_ZOOM_PX_PER_SEC.map((px, index) => (
                <option key={px} value={index}>
                  {t("asrSettingsPane.timelineZoomValue", { px })}
                </option>
              ))}
            </select>
          }
        />
      )}
    </>
  );

  // この PC の設定（表示・編集と再生・コピーと書き出し）。認識の設定を読み込み中でも出す。
  const pcSections = (
    <>
      <ScopeHeading scope="all" />
      <PrefSections displayRows={displayRows} />
    </>
  );

  const inputSection = (
    <Section category="input" defaultOpen={false}>
      <div className={styles.panelBody}>
        <InputDevicePanel
          inputDevices={inputDevices ?? null}
          onCommand={onCommand}
          backend={backend}
        />
      </div>
    </Section>
  );

  // 認識以外のアプリ共通の設定（保存・履歴・キー・データ）。読み込み中でも出す。
  const extras = (engine: ReactNode) => (
    <>
      <Section
        category="save"
        defaultOpen={false}
        info={<span>{t("asrSettingsPane.historyAtHome")}</span>}
      >
        <Group title={t("asrSettingsPane.extrasTitle")}>
          <SaveSettings backups={backups ?? null} onCommand={onCommand} />
        </Group>
        {settings && <ChangeHistorySettings settings={settings} onCommand={onCommand} />}
      </Section>

      <Section
        category="keys"
        defaultOpen={false}
        info={<span>{t("asrSettingsPane.keysFromFooter")}</span>}
      >
        <FileTransferRow
          label={t("asrSettingsPane.keysTransfer")}
          desc={t("asrSettingsPane.keysTransferDesc")}
          kinds={["exportKeyBindings", "importKeyBindings"]}
          commands={["ExportKeyBindings", "ImportKeyBindings"]}
          replaces={keyBindings?.length ?? 0}
          askPath={askPath}
          onCommand={onCommand}
        />
        <ShortcutSettings
          layout={page ? "page" : "panel"}
          overrides={keyBindings ?? []}
          onCommand={onCommand}
        />
      </Section>

      <Section category="data" defaultOpen={false}>
        <FileTransferRow
          label={t("asrSettingsPane.settingsTransfer")}
          desc={t("asrSettingsPane.settingsTransferDesc")}
          kinds={["exportSettings", "importSettings"]}
          commands={["ExportSettings", "ImportSettings"]}
          askPath={askPath}
          onCommand={onCommand}
        />
        <Row
          label={t("asrSettingsPane.otherExports")}
          desc={t("asrSettingsPane.otherExportsDesc")}
          control={
            onOpenLibrary && (
              <Button onClick={() => onOpenLibrary("dictionaries")}>{t("asrSettingsPane.openDictionaryLibrary")}</Button>
            )
          }
        />
        <Row
          label={t("asrSettingsPane.backupTitle")}
          desc={t("asrSettingsPane.backupDesc")}
          control={
            <Button onClick={() => void onCommand({ type: "BackupAppDb" })}>
              {t("asrSettingsPane.backupNow")}
            </Button>
          }
          below={
            (appDbBackups?.items ?? []).length === 0 ? (
              <span className={styles.desc}>{t("asrSettingsPane.backupEmpty")}</span>
            ) : (
              <ul className={styles.backupList}>
                {(appDbBackups?.items ?? []).map((item) => (
                  <li key={item.id} className={styles.backupRow}>
                    <span>
                      {t("asrSettingsPane.backupRow", { createdAt: formatDateTime(item.createdAt), dictionaries: item.dictionaries, terms: item.terms })}
                    </span>
                    <Button
                      onClick={() =>
                        void onCommand({ type: "RestoreAppDb", backupId: item.id })
                      }
                    >
                      {t("common.restore")}
                    </Button>
                  </li>
                ))}
              </ul>
            )
          }
        />
      </Section>

      <Section category="help" defaultOpen={false}>
        <div className={styles.panelBody}>
          <HelpPanel />
        </div>
      </Section>

      {engine}

      {backend?.appInfo && (
        <Section category="about" defaultOpen={false}>
          <div className={styles.panelBody}>
            <AboutPanel backend={backend} />
          </div>
        </Section>
      )}
    </>
  );

  if (!settings) {
    return frame(
      <>
        {pcSections}
        <p className={styles.loading}>{t("asrSettingsPane.asrLoading")}</p>
        {inputSection}
        {extras(null)}
      </>,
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

  /** このプロジェクトの切り替え（上書き）と、アプリ共通の既定に戻すリンク。 */
  const projectToggle = (
    setting: ProjectSetting,
    label: string,
    project: boolean | null,
    effective: boolean,
    feature: FeatureKey,
    disabledReason?: string | null,
  ) => {
    const note = disabledReason
      ? t("asrSettingsPane.projectToggleNote")
      : featureNote(features, feature);
    const warned = Boolean(disabledReason) || featureWarns(features, feature);
    return (
      <Row
        label={label}
        tip={
          note && (
            <InfoTip label={t("asrSettingsPane.stateOf", { label })} tone={warned ? "warn" : "info"}>
              {note}
            </InfoTip>
          )
        }
        desc={
          project == null ? (
            t("asrSettingsPane.followsCommon")
          ) : (
            <>
              {t("asrSettingsPane.projectOnly", { state: effective ? t("asrSettingsPane.on") : t("asrSettingsPane.off") })}
              <button
                type="button"
                className={styles.link}
                onClick={() => setProject(setting, null)}
              >
                {t("asrSettingsPane.backToCommon")}
              </button>
            </>
          )
        }
        control={
          <Toggle
            checked={effective}
            label={label}
            disabled={Boolean(disabledReason)}
            onChange={(value) => setProject(setting, value)}
          />
        }
      />
    );
  };

  /** すべてのプロジェクトの既定（アプリ共通）の切り替え。 */
  const appToggle = (
    key: "english" | "speakers" | "normalize",
    label: string,
    value: boolean,
  ) => (
    <Row
      label={t("asrSettingsPane.appToggleLabel", { label })}
      desc={
        key === "normalize"
          ? t("asrSettingsPane.normalizationDesc")
          : key === "english"
            ? t("asrSettingsPane.englishDesc")
            : t("asrSettingsPane.defaultScope")
      }
      control={
        <Toggle
          checked={value}
          label={t("asrSettingsPane.commonDefaultOf", { label })}
          disabled={key === "english" && Boolean(settings.englishUnavailable)}
          onChange={(v) => setApp({ [key]: v })}
        />
      }
    />
  );

  const engineRows = engineDetails(
    status ?? null,
    settings,
    features,
    voiceprints,
  );
  const activeProfiles = (voiceprints?.profiles ?? []).filter((p) => p.active);
  const knownIds = settings.knownSpeakers?.map((s) => s.id) ?? null;
  const hotwordsValue = hotwordsDraft ?? settings.hotwords.join(LIST_SEPARATOR);
  const applyHotwords = () => {
    const terms = hotwordsValue
      .split(/[,、]/)
      .map((t) => t.trim())
      .filter(Boolean);
    void onCommand({ type: "SetHotwords", terms });
    setHotwordsDraft(null);
  };
  const languageWarns = settings.languages.some((l) => l.unavailable);

  return frame(
    <>
      {settings.storageProblem && (
        <p className={styles.warnBanner} role="alert">
          {settings.storageProblem}
        </p>
      )}

      <ScopeHeading scope="project" />
      <Section category="project" defaultOpen>
        <Group title={t("asrSettingsPane.recognitionTitle")}>
          <Row
            label={t("asrSettingsPane.asrMode")}
            htmlFor="project-recognition-mode"
            desc={t("asrSettingsPane.asrModeDesc")}
            control={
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
                <option value="">{t("asrSettingsPane.followCommon")}</option>
                {RECOGNITION_MODES.map(([mode, label]) => (
                  <option key={mode} value={mode}>
                    {label}
                  </option>
                ))}
              </select>
            }
          />
          {projectToggle(
            "english",
            t("common.englishModel"),
            settings.projectEnglish,
            settings.effectiveEnglish,
            "englishModel",
            settings.englishUnavailable,
          )}
          {projectToggle(
            "normalize",
            t("asrSettingsPane.normalize"),
            settings.projectNormalize,
            settings.effectiveNormalize,
            "normalization",
          )}
        </Group>

        <Group title={t("asrSettingsPane.speakersTitle")}>
          {projectToggle(
            "speakers",
            t("common.speakerIdentification"),
            settings.projectSpeakers,
            settings.effectiveSpeakers,
            "diarization",
          )}
          <Row
            label={t("asrSettingsPane.speakerCandidates")}
            htmlFor="known-speakers"
            desc={t("asrSettingsPane.speakerCandidatesDesc")}
            control={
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
                <option value="">{t("asrSettingsPane.candidatesAll")}</option>
                <option value="limited" disabled={activeProfiles.length === 0}>
                  {t("asrSettingsPane.candidatesRegistered")}
                </option>
              </select>
            }
            below={
              knownIds != null && (
                <div className={styles.chips}>
                  {activeProfiles.map((profile) => {
                    const selected = knownIds.includes(profile.id);
                    return (
                      <button
                        key={profile.id}
                        type="button"
                        aria-pressed={selected}
                        className={[styles.chip, selected ? styles.chipOn : ""].join(" ")}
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
                        {t("asrSettingsPane.nameMissing", { name: s.name })}
                      </span>
                    ))}
                </div>
              )
            }
          />
          <Row
            label={t("asrSettingsPane.extraDictionaries")}
            tip={
              featureNote(features, "dictionaryLive") && (
                <InfoTip
                  label={t("asrSettingsPane.extraDictionariesApply")}
                  tone={featureWarns(features, "dictionaryLive") ? "warn" : "info"}
                >
                  {featureNote(features, "dictionaryLive")}
                </InfoTip>
              )
            }
            desc={
              settings.projectDictionaries.length === 0
                ? t("asrSettingsPane.noneSelected")
                : settings.projectDictionaries
                    .map((d) => `${d.name}${d.available ? "" : t("asrSettingsPane.missingSuffix")}`)
                    .join(t("common.listSeparator"))
            }
            control={
              onOpenLibrary && (
                <div className={styles.links}>
                  <button
                    type="button"
                    className={styles.link}
                    onClick={() => onOpenLibrary("voiceprints")}
                  >
                    {t("common.speakerLibrary")}
                  </button>
                  <button
                    type="button"
                    className={styles.link}
                    onClick={() => onOpenLibrary("dictionaries")}
                  >
                    {t("common.dictionaryLibrary")}
                  </button>
                </div>
              )
            }
          />
        </Group>
      </Section>

      {pcSections}

      {inputSection}

      <Section category="recognition" defaultOpen>
        

        <Group title={t("asrSettingsPane.title")}>
          <Row
            label={t("asrSettingsPane.defaultAsrMode")}
            htmlFor="recognition-mode"
            desc={RECOGNITION_MODE_HINTS[settings.recognitionMode]}
            tip={
              settings.recognitionModeNote && (
                <InfoTip label={t("asrSettingsPane.asrModeHelp")}>
                  <span>{settings.recognitionModeNote}</span>
                </InfoTip>
              )
            }
            control={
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
            }
            below={
              inputModeUsedText(settings.inputModeUsed) && (
                <span className={styles.desc} data-testid="input-mode-used">
                  {inputModeUsedText(settings.inputModeUsed)}
                </span>
              )
            }
          />
          <Row
            label={t("asrSettingsPane.mainLanguage")}
            htmlFor="primary-language"
            desc={t("asrSettingsPane.mainLanguageDesc")}
            tip={
              languageWarns && (
                <InfoTip label={t("asrSettingsPane.mainLanguageHelp")} tone="warn">
                  {settings.languages
                    .filter((l) => l.unavailable)
                    .map((l) => (
                      <span key={l.code}>
                        {l.label}: {l.unavailable}
                      </span>
                    ))}
                </InfoTip>
              )
            }
            control={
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
                  <option key={l.code} value={l.code} disabled={l.unavailable != null}>
                    {l.unavailable ? t("asrSettingsPane.cannotSelect", { label: l.label }) : l.label}
                  </option>
                ))}
              </select>
            }
          />
          {appToggle("english", t("common.englishModel"), settings.english)}
          {appToggle("normalize", t("asrSettingsPane.normalize"), settings.normalize)}
        </Group>
      </Section>

      <Section category="speakers" defaultOpen={false}>
        

        <Group title={t("asrSettingsPane.title")}>
          {appToggle("speakers", t("common.speakerIdentification"), settings.speakers)}
          <Row
            label={t("asrSettingsPane.hotwords")}
            htmlFor="hotwords"
            desc={t("asrSettingsPane.hotwordsDesc")}
            tip={
              <InfoTip
                label={t("asrSettingsPane.hotwordsApply")}
                tone={featureWarns(features, "hotwordsLive") ? "warn" : "info"}
              >
                <span>{applyLabel(settings.hotwordsApply)}</span>
                {featureNote(features, "hotwordsLive") && (
                  <span>{featureNote(features, "hotwordsLive")}</span>
                )}
              </InfoTip>
            }
            control={
              <div className={styles.inputGroup}>
                <input
                  id="hotwords"
                  className={styles.groupInput}
                  value={hotwordsValue}
                  placeholder={t("asrSettingsPane.controlPlaceholder")}
                  onChange={(e) => setHotwordsDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && hotwordsDraft != null) applyHotwords();
                  }}
                />
                <button
                  type="button"
                  className={styles.groupButton}
                  disabled={hotwordsDraft == null}
                  onClick={applyHotwords}
                >
                  {t("asrSettingsPane.apply")}
                </button>
              </div>
            }
            below={
              settings.rejectedHotwords.length > 0 && (
                <span className={styles.warn}>
                  {t("asrSettingsPane.rejectedWords", { rejectedHotwords: settings.rejectedHotwords.join(t("common.listSeparator")) })}
                </span>
              )
            }
          />
          <Row
            label={t("asrSettingsPane.suggestTerms")}
            desc={t("asrSettingsPane.suggestTermsDesc")}
            tip={
              featureNote(features, "contextCorrection") && (
                <InfoTip
                  label={t("asrSettingsPane.suggestTermsState")}
                  tone={featureWarns(features, "contextCorrection") ? "warn" : "info"}
                >
                  {featureNote(features, "contextCorrection")}
                </InfoTip>
              )
            }
            control={
              <Toggle
                checked={settings.suggestTerms}
                label={t("asrSettingsPane.suggestTerms")}
                onChange={(value) => setApp({ suggestTerms: value })}
              />
            }
          />
        </Group>
      </Section>

      {extras(
        <Section
          category="engine"
          defaultOpen={engineRows.some((r) => r.tone === "limited")}
          info={
            <span>
              {t("asrSettingsPane.info")}
            </span>
          }
        >
          <EngineDetails rows={engineRows} />
          <Row
            label={t("asrSettingsPane.applyState")}
            desc={t("asrSettingsPane.applyStateDesc")}
            control={
              <span
                className={[
                  styles.status,
                  settings.engine.kind === "applied"
                    ? styles.statusOk
                    : settings.engine.kind === "failed"
                      ? styles.statusLimited
                      : styles.statusBusy,
                ].join(" ")}
              >
                {applyLabel(settings.engine)}
              </span>
            }
          />
        </Section>,
      )}
    </>,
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
    return <p className={styles.loading}>{t("asrSettingsPane.saveSettings")}</p>;
  }
  return (
    <>
      <Row
        label={t("asrSettingsPane.autoSave")}
        htmlFor="autosave-minutes"
        desc={t("asrSettingsPane.autoSaveDesc")}
        control={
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
            <option value="">{t("asrSettingsPane.autoSaveOff")}</option>
            {Array.from({ length: 12 }, (_, i) => (i + 1) * 10).map((m) => (
              <option key={m} value={m}>
                {t("asrSettingsPane.everyMinutes", { m })}
              </option>
            ))}
          </select>
        }
      />
      <Row
        label={t("asrSettingsPane.backupInterval")}
        htmlFor="backup-minutes"
        desc={t("asrSettingsPane.backupIntervalDesc", { min: BACKUP_MINUTES.min, max: BACKUP_MINUTES.max, step: BACKUP_MINUTES.step })}
        control={
          <span className={styles.unitInput}>
            <input
              id="backup-minutes"
              className={styles.number}
              type="number"
              min={BACKUP_MINUTES.min}
              max={BACKUP_MINUTES.max}
              step={BACKUP_MINUTES.step}
              value={shown}
              onChange={(e) => setIntervalDraft(e.target.value)}
              onBlur={commitInterval}
              onKeyDown={(e) => {
                if (e.key === "Enter") commitInterval();
              }}
            />
            <span className={styles.unit}>{t("asrSettingsPane.unitMinutes")}</span>
          </span>
        }
      />
    </>
  );
}
