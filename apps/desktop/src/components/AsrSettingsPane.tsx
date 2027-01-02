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
  Search,
  X,
  type LucideIcon,
  FolderOpen,
} from "lucide-react";
import { createContext, Fragment, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import {
  DEFAULT_UI_PREFS,
  BODY_SIZE_MAX,
  BODY_SIZE_MIN,
  ICON_SIZES,
  DARK_THEMES,
  FONTS,
  LIGHT_THEMES,
  REWIND_CHOICES,
  SEEK_CHOICES,
  SLOW_RATE_CHOICES,
  updateUiPrefs,
  useUiPrefs,
  type CopyTime,
  type FontId,
  type IconSize,
  type ThemeMode,
} from "../app/uiPrefs.ts";
import { loadPref, savePref } from "../app/localPref.ts";
import { matchesWords, nodeText, searchWords } from "../app/settingsSearch.ts";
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
import { AUTOSAVE_MAX_MINUTES, BACKUP_MAX_MINUTES, BACKUP_MIN_MINUTES, MINUTES_STEP } from "../app/limits.ts";
import { useShortcutKeys } from "../app/shortcutHints.tsx";
import { tr } from "../i18n.ts";

const RECOGNITION_MODES: [RecognitionMode, string][] = [
  ["auto", tr("asrSettingsPane.autoRecognitionModes")],
  ["mix", tr("asrSettingsPane.mixRecognitionModes")],
  ["separate", tr("asrSettingsPane.separateRecognitionModes")],
];

const RECOGNITION_MODE_HINTS: Record<RecognitionMode, string> = {
  auto: tr("asrSettingsPane.recognitionModeHintsAuto"),
  mix: tr("asrSettingsPane.recognitionModeHintsMix"),
  separate:
    tr("asrSettingsPane.recognitionModeHintsSeparate"),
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
  /** 初めから詳細設定（すべての項目）を出す。無ければ基本設定だけ。 */
  initialDetail?: boolean;
}

/** 機能の状態。使えるときは何も出さない。 */
function featureNote(features: FeatureEntry[], key: FeatureKey): string | null {
  const entry = features.find((f) => f.key === key);
  if (!entry) return null;
  switch (entry.state.kind) {
    case "available":
      return null;
    case "experimental":
      return tr("asrSettingsPane.experimentalFeatureNote");
    case "modelDependent":
      return tr("asrSettingsPane.modelDependentFeatureNote");
    case "unverified":
      return tr("asrSettingsPane.unverifiedFeatureNote");
    case "unavailable":
      return tr("asrSettingsPane.unavailableFeatureNote", { reason: entry.state.reason });
  }
}

/** 使えないときだけ警告色にする。試験的・モデル依存は説明。 */
function featureWarns(features: FeatureEntry[], key: FeatureKey): boolean {
  return features.find((f) => f.key === key)?.state.kind === "unavailable";
}

function applyLabel(apply: AsrSettingsView["engine"]): string {
  switch (apply.kind) {
    case "applied":
      return tr("asrSettingsPane.appliedApplyLabel");
    case "waitingForIdle":
      return tr("asrSettingsPane.waitingForIdleApplyLabel");
    case "applying":
      return tr("asrSettingsPane.applyingApplyLabel");
    case "failed":
      return tr("asrSettingsPane.failedApplyLabel", { reason: apply.reason });
  }
}

type ProjectSetting = "normalize" | "english" | "speakers";

/** 設定の効く範囲の大分類（左の一覧と「すべて表示」の見出し）。設定はどれもユーザーの領域に保存する。 */
type SettingScope = "all" | "project";

/** 編集中のプロジェクトの名前（「〇〇のみ」の見出しに使う）。 */
const ProjectNameContext = createContext<string | null>(null);

function projectLabel(name: string | null): string {
  return name ? tr("asrSettingsPane.projectLabel", { name: name.replace(/\.vdoc$/i, "") }) : tr("asrSettingsPane.projectLabel2");
}

function scopeTitle(scope: SettingScope, projectName: string | null): string {
  return scope === "all" ? tr("asrSettingsPane.scopeTitle") : projectLabel(projectName);
}

const SCOPE_SUMMARY: Record<SettingScope, string> = {
  all: tr("asrSettingsPane.scopeSummaryAll"),
  project: tr("asrSettingsPane.scopeSummaryProject"),
};

const SCOPE_DESC: Record<SettingScope, string> = {
  all: tr("asrSettingsPane.scopeDescAll"),
  project: tr("asrSettingsPane.scopeDescProject"),
};

/** 大分類の見出し（「すべて表示」と歯車のパネルで出す。分類を選んでいるときは出さない）。 */
function ScopeHeading({ scope }: { scope: SettingScope }) {
  const view = useContext(PageView);
  const projectName = useContext(ProjectNameContext);
  if (!view.detail || view.words.length > 0) return null;
  if (view.page && view.category !== "all") return null;
  const title = scopeTitle(scope, projectName);
  return (
    <div className={styles.scopeHeading}>
      <h2 className={styles.scopeTitle}>{title}</h2>
      <span className={styles.scopeSummary}>{SCOPE_SUMMARY[scope]}</span>
      <InfoTip label={tr("asrSettingsPane.scopeHeadingLabel", { title })}>{SCOPE_DESC[scope]}</InfoTip>
    </div>
  );
}

/** 検索で、その項目の文字に足して探す見出し（節とまとまりの名前）。 */
const SearchScope = createContext("");

/**
 * 検索に合ったときだけ中身を出す（探していなければ、いつも出す）。
 * 中に合うものが無い節・まとまりは、`data-found` の有無を見て CSS で隠す。
 */
function Found({ text, children }: { text: string; children: ReactNode }) {
  const { words } = useContext(PageView);
  const scope = useContext(SearchScope);
  if (words.length === 0) return children;
  if (!matchesWords(words, `${scope} ${text}`)) return null;
  return <div data-found="">{children}</div>;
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
  basic = false,
}: {
  label: string;
  /** 基本設定にも出す（無ければ詳細設定だけ）。 */
  basic?: boolean;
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
  const view = useContext(PageView);
  const scope = useContext(SearchScope);
  if (!view.detail && !basic) return null;
  const searching = view.words.length > 0;
  if (searching && !matchesWords(view.words, [scope, label, nodeText(desc), nodeText(control)].join(" "))) {
    return null;
  }
  return (
    <div className={styles.row} data-testid={testId} data-found={searching ? "" : undefined}>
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
  全プロジェクト共通の既定: tr("asrSettingsPane.groupNotesK"),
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
  const view = useContext(PageView);
  const scope = useContext(SearchScope);
  // 基本設定は項目が少ないので、まとまりの見出しを出さない。
  if (!view.detail) return children;
  return (
    <div className={styles.group} role="group" aria-label={title}>
      <h3 className={styles.groupTitle}>{title}</h3>
      {GROUP_NOTES[title] && <p className={styles.groupNote}>{GROUP_NOTES[title]}</p>}
      {appliesTo && (
        <p className={styles.appliesTo}>
          <span className={styles.appliesLabel}>{tr("asrSettingsPane.groupText")}</span>
          {appliesTo.map((name) => (
            <span key={name} className={styles.formatChip}>
              {name}
            </span>
          ))}
        </p>
      )}
      <SearchScope.Provider value={`${scope} ${title}`}>{children}</SearchScope.Provider>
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
            {tr("asrSettingsPane.themePickerText")}<span className={styles.swatchAccent} style={{ background: theme.swatch[2] }} />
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
  const seekKeys = useShortcutKeys("seekBack", "seekForward");
  const prefs = useUiPrefs();
  return (
    <>
      <Section category="display" defaultOpen>
        <Group title={tr("asrSettingsPane.prefSectionsTitle")}>
        <Row
          basic
          label={tr("asrSettingsPane.themeModeLabel")}
          htmlFor="theme-mode"
          desc={tr("asrSettingsPane.themeModeDesc")}
          control={
            <select
              id="theme-mode"
              className={styles.select}
              value={prefs.themeMode}
              onChange={(e) => updateUiPrefs({ themeMode: e.target.value as ThemeMode })}
            >
              <option value="system">{tr("asrSettingsPane.themeModeText")}</option>
              <option value="light">{tr("asrSettingsPane.themeModeText2")}</option>
              <option value="dark">{tr("asrSettingsPane.themeModeText3")}</option>
            </select>
          }
        />
        <Row
          label={tr("asrSettingsPane.prefSectionsLabel")}
          below={
            <ThemePicker
              name={tr("asrSettingsPane.prefSectionsLabel")}
              value={prefs.lightTheme}
              themes={LIGHT_THEMES}
              onChange={(lightTheme) => updateUiPrefs({ lightTheme })}
            />
          }
        />
        <Row
          label={tr("asrSettingsPane.prefSectionsLabel2")}
          below={
            <ThemePicker
              name={tr("asrSettingsPane.prefSectionsLabel2")}
              value={prefs.darkTheme}
              themes={DARK_THEMES}
              onChange={(darkTheme) => updateUiPrefs({ darkTheme })}
            />
          }
        />
        <Row
          label={tr("asrSettingsPane.bodyFontLabel")}
          htmlFor="body-font"
          desc={tr("asrSettingsPane.bodyFontDesc")}
          control={
            <FontSelect id="body-font" value={prefs.bodyFont} onChange={(bodyFont) => updateUiPrefs({ bodyFont })} />
          }
        />
        <Row
          basic
          label={tr("asrSettingsPane.bodySizeLabel")}
          htmlFor="body-size"
          desc={tr("asrSettingsPane.bodySizeDesc", { size: DEFAULT_UI_PREFS.bodySize })}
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
          basic
          label={tr("asrSettingsPane.buttonSizeLabel")}
          htmlFor="button-size"
          desc={tr("asrSettingsPane.buttonSizeDesc")}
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
          label={tr("asrSettingsPane.uiFontLabel")}
          htmlFor="ui-font"
          desc={tr("asrSettingsPane.uiFontDesc")}
          control={<FontSelect id="ui-font" value={prefs.uiFont} onChange={(uiFont) => updateUiPrefs({ uiFont })} />}
        />
        </Group>
        <Group title={tr("asrSettingsPane.prefSectionsTitle2")}>
          <Row
            label={tr("common.quickMenu")}
            desc={tr("asrSettingsPane.prefSectionsDesc")}
            below={<QuickMenuEditor />}
          />
          <Row
            label={tr("common.sideMenu")}
            desc={tr("asrSettingsPane.prefSectionsDesc2")}
            below={<SideMenuEditor />}
          />
          <Row label={tr("asrSettingsPane.prefSectionsLabel3")} desc={tr("asrSettingsPane.prefSectionsDesc3")} below={<PlayerChooser />} />
        </Group>
        <Group title={tr("asrSettingsPane.prefSectionsTitle3")}>{displayRows}</Group>
      </Section>

      <Section category="editing" defaultOpen={false}>
        <Row
          label={tr("asrSettingsPane.prefSectionsLabel4")}
          desc={tr("asrSettingsPane.prefSectionsDesc4")}
          control={
            <Toggle
              checked={prefs.assist.pauseOnTyping}
              label={tr("asrSettingsPane.prefSectionsLabel4")}
              onChange={(pauseOnTyping) => updateUiPrefs({ assist: { pauseOnTyping } })}
            />
          }
        />
        <Row
          label={tr("asrSettingsPane.assistSeekLabel")}
          htmlFor="assist-seek"
          desc={tr("asrSettingsPane.assistSeekDesc", { keys: seekKeys })}
          control={
            <select
              id="assist-seek"
              className={styles.select}
              value={prefs.assist.seekSec}
              onChange={(e) => updateUiPrefs({ assist: { seekSec: Number(e.target.value) } })}
            >
              {SEEK_CHOICES.map((sec) => (
                <option key={sec} value={sec}>
                  {tr("asrSettingsPane.assistRewindText2", { sec })}
                  {sec === DEFAULT_UI_PREFS.assist.seekSec ? tr("common.defaultMark") : ""}
                </option>
              ))}
            </select>
          }
        />
        <Row
          label={tr("asrSettingsPane.assistRewindLabel")}
          htmlFor="assist-rewind"
          desc={tr("asrSettingsPane.assistRewindDesc")}
          control={
            <select
              id="assist-rewind"
              className={styles.select}
              value={prefs.assist.rewindSec}
              onChange={(e) => updateUiPrefs({ assist: { rewindSec: Number(e.target.value) } })}
            >
              {REWIND_CHOICES.map((sec) => (
                <option key={sec} value={sec}>
                  {sec === 0 ? tr("asrSettingsPane.assistRewindText") : tr("asrSettingsPane.assistRewindText2", { sec })}
                </option>
              ))}
            </select>
          }
        />
        <Row
          label={tr("asrSettingsPane.assistSlowLabel")}
          htmlFor="assist-slow"
          desc={tr("asrSettingsPane.assistSlowDesc", { keys: slowKeys })}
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
        <Group title={tr("asrSettingsPane.prefSectionsTitle4")}>
          <Found text="">
          <table className={styles.formatMap}>
            <thead>
              <tr>
                <th scope="col">{tr("asrSettingsPane.prefSectionsText")}</th>
                <th scope="col">{tr("asrSettingsPane.prefSectionsText2")}</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <th scope="row">{tr("asrSettingsPane.prefSectionsText3")}</th>
                <td>{tr("asrSettingsPane.prefSectionsText4")}</td>
              </tr>
              <tr>
                <th scope="row">{tr("asrSettingsPane.prefSectionsText5")}</th>
                <td>{tr("asrSettingsPane.prefSectionsText6")}</td>
              </tr>
              <tr>
                <th scope="row">{tr("asrSettingsPane.prefSectionsText7")}</th>
                <td>{tr("asrSettingsPane.prefSectionsText8")}</td>
              </tr>
              <tr>
                <th scope="row">{tr("asrSettingsPane.prefSectionsText9")}</th>
                <td>{tr("asrSettingsPane.prefSectionsText10")}</td>
              </tr>
            </tbody>
          </table>
          </Found>
        </Group>
        <Group title={tr("asrSettingsPane.prefSectionsTitle5")} appliesTo={[tr("asrSettingsPane.prefSectionsAppliesTo")]}>
          <Row
            label={tr("common.speakerName")}
            desc={tr("asrSettingsPane.prefSectionsDesc5")}
            control={
              <Toggle
                checked={prefs.copy.speaker}
                label={tr("asrSettingsPane.prefSectionsLabel5")}
                onChange={(speaker) => updateUiPrefs({ copy: { speaker } })}
              />
            }
          />
          <Row
            label={tr("common.time")}
            htmlFor="copy-time"
            control={
              <select
                id="copy-time"
                className={styles.select}
                value={prefs.copy.time}
                onChange={(e) => updateUiPrefs({ copy: { time: e.target.value as CopyTime } })}
              >
                <option value="none">{tr("asrSettingsPane.copyTimeText")}</option>
                <option value="start">{tr("asrSettingsPane.copyTimeText2")}</option>
                <option value="range">{tr("asrSettingsPane.copyTimeText3")}</option>
              </select>
            }
          />
          <Row
            label={tr("asrSettingsPane.prefSectionsLabel6")}
            desc={tr("asrSettingsPane.prefSectionsDesc6")}
            control={
              <Toggle
                checked={prefs.copy.joinSpeaker}
                label={tr("asrSettingsPane.prefSectionsLabel6")}
                onChange={(joinSpeaker) => updateUiPrefs({ copy: { joinSpeaker } })}
              />
            }
          />
          <Row
            label={tr("asrSettingsPane.prefSectionsLabel7")}
            desc={tr("asrSettingsPane.prefSectionsDesc7")}
            control={
              <Toggle
                checked={prefs.copy.paragraphGap}
                label={tr("asrSettingsPane.prefSectionsLabel7")}
                onChange={(paragraphGap) => updateUiPrefs({ copy: { paragraphGap } })}
              />
            }
          />
          <Row
            label={tr("asrSettingsPane.prefSectionsLabel8")}
            desc={tr("asrSettingsPane.prefSectionsDesc8")}
            control={
              <Toggle
                checked={prefs.copy.notes}
                label={tr("asrSettingsPane.prefSectionsLabel9")}
                onChange={(notes) => updateUiPrefs({ copy: { notes } })}
              />
            }
          />
        </Group>
        <Group title={tr("asrSettingsPane.prefSectionsTitle6")} appliesTo={[tr("asrSettingsPane.prefSectionsAppliesTo2"), tr("asrSettingsPane.prefSectionsAppliesTo3")]}>
          <Row
            label={tr("asrSettingsPane.subCharsLabel")}
            htmlFor="sub-chars"
            desc={tr("asrSettingsPane.subCharsDesc")}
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
                <span className={styles.unit}>{tr("asrSettingsPane.subCharsText")}</span>
              </span>
            }
          />
          <Row
            label={tr("asrSettingsPane.subLinesLabel")}
            htmlFor="sub-lines"
            control={
              <select
                id="sub-lines"
                className={styles.select}
                value={prefs.subtitle.maxLines}
                onChange={(e) => updateUiPrefs({ subtitle: { maxLines: Number(e.target.value) } })}
              >
                <option value={1}>{tr("asrSettingsPane.subLinesText")}</option>
                <option value={2}>{tr("asrSettingsPane.subLinesText2")}</option>
                <option value={3}>{tr("asrSettingsPane.subLinesText3")}</option>
              </select>
            }
          />
          <Row
            label={tr("asrSettingsPane.subSecondsLabel")}
            htmlFor="sub-seconds"
            desc={tr("asrSettingsPane.subSecondsDesc")}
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
                <span className={styles.unit}>{tr("asrSettingsPane.subSecondsText")}</span>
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
    <Group title={tr("common.changeHistory")}>
      <Row
        label={tr("asrSettingsPane.historyEditorNameLabel")}
        htmlFor="history-editor-name"
        desc={tr("asrSettingsPane.historyEditorNameDesc", { defaultEditorName: settings.defaultEditorName })}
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
        label={tr("asrSettingsPane.changeHistorySettingsLabel")}
        desc={tr("asrSettingsPane.changeHistorySettingsDesc")}
        control={
          <Toggle
            checked={settings.recordChanges}
            label={tr("asrSettingsPane.changeHistorySettingsLabel")}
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
                if (path) void run(commands[0], path, tr("asrSettingsPane.fileTransferRowRun", { path }));
              })
            }
          >
            {tr("common.export")}
          </Button>
          <Button
            disabled={!askPath}
            onClick={() =>
              void pick(kinds[1]).then((path) => {
                if (!path) return;
                if (replaces > 0) setPending(path);
                else void run(commands[1], path, tr("asrSettingsPane.fileTransferRowRun2"));
              })
            }
          >
            {tr("asrSettingsPane.fileTransferRowText")}
          </Button>
        </div>
      }
      below={
        pending ? (
          <div className={styles.confirm} role="alert">
            <span>{tr("asrSettingsPane.fileTransferRowText2", { replaces })}</span>
            <Button
              variant="primary"
              autoFocus
              onClick={() => void run(commands[1], pending, tr("asrSettingsPane.fileTransferRowRun2"))}
            >
              {tr("asrSettingsPane.fileTransferRowText3")}
            </Button>
            <Button onClick={() => setPending(null)}>{tr("common.quit")}</Button>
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
  { key: "all", title: tr("asrSettingsPane.allTitle"), icon: LayoutList },
  { key: "project", title: tr("asrSettingsPane.projectTitle"), icon: FolderOpen, scope: "project" },
  { key: "display", title: tr("common.view"), icon: Monitor, scope: "all" },
  { key: "editing", title: tr("asrSettingsPane.editingTitle"), icon: Headphones, scope: "all" },
  { key: "output", title: tr("asrSettingsPane.outputTitle"), icon: ClipboardCopy, scope: "all" },
  { key: "input", title: tr("asrSettingsPane.inputTitle"), icon: Mic, scope: "all" },
  { key: "recognition", title: tr("asrSettingsPane.recognitionTitle"), icon: AudioLines, scope: "all" },
  { key: "speakers", title: tr("asrSettingsPane.speakersTitle"), icon: Users, scope: "all" },
  { key: "save", title: tr("asrSettingsPane.saveTitle"), icon: Save, scope: "all" },
  { key: "keys", title: tr("asrSettingsPane.keysTitle"), icon: Keyboard, scope: "all" },
  { key: "data", title: tr("asrSettingsPane.dataTitle"), icon: DatabaseBackup, scope: "all" },
  { key: "help", title: tr("asrSettingsPane.helpTitle"), icon: CircleHelp },
  { key: "engine", title: tr("asrSettingsPane.engineTitle"), icon: Cpu },
  { key: "about", title: tr("asrSettingsPane.aboutTitle"), icon: Info },
];

/** 説明の長い 2 つは、見出しと質問だけを検索の対象にする。 */
const HELP_TEXT = [
  tr("helpPanel.text"),
  tr("helpPanel.text12"),
  tr("helpPanel.text13"),
  tr("helpPanel.text15"),
  tr("helpPanel.text17"),
  tr("helpPanel.text19"),
  tr("helpPanel.text21"),
  tr("helpPanel.text23"),
  tr("helpPanel.text25"),
  tr("helpPanel.text27"),
].join(" ");
const ABOUT_TEXT = [
  tr("aboutPanel.text"),
  tr("aboutPanel.groupLabelApp"),
  tr("aboutPanel.groupLabelAsr"),
  tr("aboutPanel.text4", { groupLabel: "" }),
].join(" ");

/** 基本設定に出す分類（中の項目は `basic` を付けたものだけ）。残りは詳細設定で出す。 */
const BASIC_CATEGORIES: readonly Category[] = [
  "display",
  "input",
  "recognition",
  "speakers",
  "save",
  "help",
  "about",
];

const CATEGORY_KEY = "desktop-asr.settingsCategory";
function loadCategory(): Category {
  const raw = loadPref(CATEGORY_KEY);
  if (raw === "appearance") return "display";
  if (raw === "history") return "save";
  return CATEGORIES.some((c) => c.key === raw) ? (raw as Category) : "all";
}

/** 画面いっぱいの設定（ワークスペース）では節を開閉しないカードにし、選んだ分類だけ出す。 */
const PageView = createContext<{
  page: boolean;
  category: Category;
  /** 詳細設定（すべての項目）を出している。 */
  detail: boolean;
  /** 基本設定に出す分類。 */
  basics: readonly Category[];
  /** 探している語（無ければ空）。探している間は、分類と基本・詳細に関係なく全部から出す。 */
  words: readonly string[];
}>({
  page: false,
  category: "all",
  detail: true,
  basics: BASIC_CATEGORIES,
  words: [],
});

/** 基本設定と詳細設定の切り替え（検索の間はどちらでもない）。 */
function DetailSwitch({ detail, onChange }: { detail: boolean | null; onChange: (detail: boolean) => void }) {
  return (
    <div className={styles.levels} role="radiogroup" aria-label={tr("asrSettingsPane.levelLabel")}>
      {[false, true].map((value) => (
        <button
          key={String(value)}
          type="button"
          role="radio"
          aria-checked={detail === value}
          className={[styles.level, detail === value ? styles.levelOn : ""].join(" ")}
          onClick={() => onChange(value)}
        >
          {value ? tr("asrSettingsPane.levelDetail") : tr("asrSettingsPane.levelBasic")}
        </button>
      ))}
    </div>
  );
}

/** 設定を探す欄。開いたらすぐ打てるように、ここから始める。Esc で検索をやめる。 */
function SettingsSearch({ value, onChange }: { value: string; onChange: (value: string) => void }) {
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => ref.current?.focus({ preventScroll: true }), []);
  return (
    <div className={styles.find}>
      <Search size={15} aria-hidden="true" className={styles.findIcon} />
      <input
        ref={ref}
        data-autofocus
        type="text"
        role="searchbox"
        className={styles.findInput}
        value={value}
        placeholder={tr("asrSettingsPane.searchLabel")}
        aria-label={tr("asrSettingsPane.searchLabel")}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => {
          if (e.key !== "Escape" || e.nativeEvent.isComposing || value === "") return;
          e.preventDefault();
          e.stopPropagation();
          onChange("");
        }}
      />
      {value !== "" && (
        <button
          type="button"
          className={styles.findClear}
          aria-label={tr("asrSettingsPane.searchClear")}
          title={tr("asrSettingsPane.searchClear")}
          onClick={() => {
            onChange("");
            ref.current?.focus();
          }}
        >
          <X size={14} aria-hidden="true" />
        </button>
      )}
    </div>
  );
}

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
  // 基本設定は短いので、初めから開いておく（入力はマイクを使い始めるので、開いてから）。
  const searching = view.words.length > 0;
  const openKey = view.detail ? title : `basic:${title}`;
  const [open, setOpenState] = useState(() =>
    loadSectionOpen(
      openKey,
      view.detail ? defaultOpen : !["input", "help", "about"].includes(category),
    ),
  );
  const setOpen = (next: boolean) => {
    setOpenState(next);
    saveSectionOpen(openKey, next);
  };
  if (!view.detail && !view.basics.includes(category)) return null;
  const body = <SearchScope.Provider value={title}>{children}</SearchScope.Provider>;
  if (view.page) {
    // 説明の長い 2 つは、分類を選んだときだけ出す。
    if (!view.detail && view.category === "all" && (category === "help" || category === "about")) {
      return null;
    }
    if (view.category !== "all" && view.category !== category) return null;
    return (
      <section className={styles.card} aria-label={title} id={`settings-${category}`}>
        <h2 className={styles.cardTitle}>
          <Icon size={18} aria-hidden="true" className={styles.cardIcon} />
          {title}
          {info && <InfoTip label={tr("asrSettingsPane.sectionLabel", { title })}>{info}</InfoTip>}
          {scope && <span className={styles.cardScope}>{scopeTitle(scope, projectName)}</span>}
        </h2>
        <div className={styles.cardBody}>{body}</div>
      </section>
    );
  }
  const shown = open || searching;
  const Chevron = shown ? ChevronDown : ChevronRight;
  return (
    <section className={styles.section}>
      <div className={styles.sectionHead}>
        <button
          type="button"
          className={styles.sectionHeader}
          aria-expanded={shown}
          disabled={searching}
          onClick={() => setOpen(!open)}
        >
          <Chevron size={14} aria-hidden="true" />
          {title}
        </button>
        {info && (
          <span className={styles.sectionInfo}>
            <InfoTip label={tr("asrSettingsPane.sectionLabel", { title })}>{info}</InfoTip>
          </span>
        )}
      </div>
      {shown && <div className={styles.sectionBody}>{body}</div>}
    </section>
  );
}

/** ワークスペースの設定の左の分類。押すとその節だけを右に出す。 */
function CategoryNav({
  active,
  onSelect,
  hasAbout,
}: {
  /** 選んでいる分類（検索の間は無し）。 */
  active: Category | null;
  onSelect: (category: Category) => void;
  hasAbout: boolean;
}) {
  const projectName = useContext(ProjectNameContext);
  const { detail, basics } = useContext(PageView);
  return (
    <nav className={styles.catNav} aria-label={tr("asrSettingsPane.categoryNavLabel")}>
      <ul className={styles.catList}>
        {CATEGORIES.filter(
          (c) =>
            (c.key !== "about" || hasAbout) &&
            (detail || c.key === "all" || basics.includes(c.key)),
        ).map(
          ({ key, title, icon: Icon, scope }, index, list) => {
            const prev = list[index - 1];
            const group =
              detail && scope && prev?.scope !== scope ? scopeTitle(scope, projectName) : null;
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
                    aria-label={scope ? tr("common.withNote", { text: title, note: scopeTitle(scope, projectName) }) : undefined}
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
  initialDetail = false,
}: AsrSettingsPaneProps) {
  const zoomKeys = useShortcutKeys("zoomIn", "zoomOut");
  const closeHint = tr("asrSettingsPane.closeHint");
  const [hotwordsDraft, setHotwordsDraft] = useState<string | null>(null);
  const [category, setCategoryState] = useState<Category>(loadCategory);
  const hasAbout = Boolean(backend?.appInfo);
  const [detail, setDetailState] = useState(initialDetail);
  const [query, setQuery] = useState("");
  const words = searchWords(query);
  const searching = words.length > 0;
  const setDetail = (next: boolean) => {
    setQuery("");
    setDetailState(next);
  };
  const engineRows = settings ? engineDetails(status, settings, features, voiceprints) : [];
  const overridden =
    settings != null &&
    [settings.projectEnglish, settings.projectNormalize, settings.projectSpeakers].some((v) => v != null);
  // この文書だけの値を変えてある・設定の反映に失敗した・メモリが足りないときは、基本設定にも出す。
  const basics = [
    ...BASIC_CATEGORIES,
    ...(overridden ? (["project"] as const) : []),
    ...(settings?.engine.kind === "failed" || (status?.limitedByMemory.length ?? 0) > 0
      ? (["engine"] as const)
      : []),
  ];
  const shownCategory =
    (category === "about" && !hasAbout) || (!detail && !basics.includes(category)) ? "all" : category;
  const setCategory = (next: Category) => {
    setQuery("");
    setCategoryState(next);
    savePref(CATEGORY_KEY, next);
  };

  const header = (
    <div className={styles.header}>
      <h2 className={styles.title}>
        {tr("common.settings")}
        <InfoTip label={tr("asrSettingsPane.headerLabel")}>
          <span>{tr("asrSettingsPane.headerText")}</span>
          <span>{tr("asrSettingsPane.headerText2")}</span>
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

  const search = <SettingsSearch value={query} onChange={setQuery} />;
  // 何も合わないときだけ CSS で出す。
  const none = searching && (
    <p className={styles.findNone} role="status">
      {tr("asrSettingsPane.searchNone", { query: query.trim() })}
    </p>
  );
  const frame = (content: ReactNode) => (
    <ProjectNameContext.Provider value={projectName}>
    <PageView.Provider
      value={{ page, category: searching ? "all" : shownCategory, detail: detail || searching, basics, words }}
    >
      <aside className={paneClass} aria-label={tr("common.settings")}>
        {page ? (
          <div className={styles.split}>
            <div className={styles.catSide}>
              {search}
              <DetailSwitch detail={searching ? null : detail} onChange={setDetail} />
              <CategoryNav
                active={searching ? null : shownCategory}
                onSelect={setCategory}
                hasAbout={hasAbout}
              />
            </div>
            <div key={String(detail)} className={styles.content} data-searching={searching || undefined}>
              {content}
              {none}
            </div>
          </div>
        ) : (
          <>
            {header}
            <div className={styles.levelBar}>
              {search}
              <DetailSwitch detail={searching ? null : detail} onChange={setDetail} />
            </div>
            <div key={String(detail)} className={styles.body} data-searching={searching || undefined}>
              {content}
              {none}
            </div>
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
          label={tr("asrSettingsPane.lineHeightLabel")}
          htmlFor="line-height"
          desc={tr("asrSettingsPane.lineHeightDesc", { defaultLineHeight: DEFAULT_LINE_HEIGHT })}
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
              <span className={styles.unit}>{tr("asrSettingsPane.lineHeightText")}</span>
            </span>
          }
        />
      )}
      {settings && (
        <Row
          label={tr("asrSettingsPane.displayRowsLabel")}
          desc={tr("asrSettingsPane.displayRowsDesc")}
          control={
            <Toggle
              checked={settings.livePartials}
              label={tr("asrSettingsPane.displayRowsLabel")}
              onChange={(enabled) => void onCommand({ type: "SetLivePartials", enabled })}
            />
          }
        />
      )}
      {partialRate != null && onPartialRate && (
        <Row
          label={tr("asrSettingsPane.partialRateLabel")}
          htmlFor="partial-rate"
          desc={tr("asrSettingsPane.partialRateDesc")}
          control={
            <select
              id="partial-rate"
              className={styles.select}
              value={partialRate}
              onChange={(e) => onPartialRate(Number(e.target.value))}
            >
              {PARTIAL_RATES.map((rate) => (
                <option key={rate} value={rate}>
                  {rate === 0 ? tr("asrSettingsPane.partialRateText") : tr("asrSettingsPane.partialRateText2", { rate })}
                  {rate === DEFAULT_PARTIAL_RATE ? tr("common.defaultMark") : ""}
                </option>
              ))}
            </select>
          }
        />
      )}
      {showSpeakers != null && onShowSpeakers && (
        <Row
          basic
          label={tr("asrSettingsPane.displayRowsLabel2")}
          desc={tr("asrSettingsPane.displayRowsDesc2")}
          control={
            <Toggle
              checked={showSpeakers}
              label={tr("asrSettingsPane.displayRowsLabel2")}
              onChange={onShowSpeakers}
            />
          }
        />
      )}
      {timelineZoom != null && onTimelineZoom && (
        <Row
          label={tr("asrSettingsPane.timelineZoomLabel")}
          htmlFor="timeline-zoom"
          desc={tr("asrSettingsPane.timelineZoomDesc", { keys: zoomKeys })}
          control={
            <select
              id="timeline-zoom"
              className={styles.select}
              value={timelineZoom}
              onChange={(e) => onTimelineZoom(Number(e.target.value))}
            >
              {TIMELINE_ZOOM_PX_PER_SEC.map((px, index) => (
                <option key={px} value={index}>
                  {tr("asrSettingsPane.timelineZoomText", { px })}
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
      <Found
        text={[tr("inputDevicePanel.label"), tr("inputDevicePanel.levelMetersLabel"), tr("common.microphone")].join(" ")}
      >
        <div className={styles.panelBody}>
          <InputDevicePanel
            inputDevices={inputDevices ?? null}
            onCommand={onCommand}
            backend={backend}
          />
        </div>
      </Found>
    </Section>
  );

  // 認識以外のアプリ共通の設定（保存・履歴・キー・データ）。読み込み中でも出す。
  const extras = (engine: ReactNode) => (
    <>
      <Section
        category="save"
        defaultOpen={false}
        info={<span>{tr("asrSettingsPane.extrasText")}</span>}
      >
        <Group title={tr("asrSettingsPane.extrasTitle")}>
          <SaveSettings backups={backups ?? null} onCommand={onCommand} />
        </Group>
        {settings && <ChangeHistorySettings settings={settings} onCommand={onCommand} />}
      </Section>

      <Section
        category="keys"
        defaultOpen={false}
        info={<span>{tr("asrSettingsPane.extrasText2")}</span>}
      >
        <FileTransferRow
          label={tr("asrSettingsPane.extrasLabel")}
          desc={tr("asrSettingsPane.extrasDesc")}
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
          find={matchesWords(words, tr("asrSettingsPane.keysTitle")) ? [] : words}
          marked={searching}
        />
      </Section>

      <Section category="data" defaultOpen={false}>
        <FileTransferRow
          label={tr("asrSettingsPane.extrasLabel2")}
          desc={tr("asrSettingsPane.extrasDesc2")}
          kinds={["exportSettings", "importSettings"]}
          commands={["ExportSettings", "ImportSettings"]}
          askPath={askPath}
          onCommand={onCommand}
        />
        <Row
          label={tr("asrSettingsPane.extrasLabel3")}
          desc={tr("asrSettingsPane.extrasDesc3")}
          control={
            onOpenLibrary && (
              <Button onClick={() => onOpenLibrary("dictionaries")}>{tr("asrSettingsPane.extrasText3")}</Button>
            )
          }
        />
        <Row
          label={tr("asrSettingsPane.extrasLabel4")}
          desc={tr("asrSettingsPane.extrasDesc4")}
          control={
            <Button onClick={() => void onCommand({ type: "BackupAppDb" })}>
              {tr("asrSettingsPane.extrasText4")}
            </Button>
          }
          below={
            (appDbBackups?.items ?? []).length === 0 ? (
              <span className={styles.desc}>{tr("asrSettingsPane.extrasText5")}</span>
            ) : (
              <ul className={styles.backupList}>
                {(appDbBackups?.items ?? []).map((item) => (
                  <li key={item.id} className={styles.backupRow}>
                    <span>
                      {tr("asrSettingsPane.extrasText6", { dateTime: formatDateTime(item.createdAt), dictionaries: item.dictionaries, terms: item.terms })}
                    </span>
                    <Button
                      onClick={() =>
                        void onCommand({ type: "RestoreAppDb", backupId: item.id })
                      }
                    >
                      {tr("common.restore")}
                    </Button>
                  </li>
                ))}
              </ul>
            )
          }
        />
      </Section>

      <Section category="help" defaultOpen={false}>
        <Found text={HELP_TEXT}>
          <div className={styles.panelBody}>
            <HelpPanel />
          </div>
        </Found>
      </Section>

      {engine}

      {backend?.appInfo && (
        <Section category="about" defaultOpen={false}>
          <Found text={ABOUT_TEXT}>
            <div className={styles.panelBody}>
              <AboutPanel backend={backend} />
            </div>
          </Found>
        </Section>
      )}
    </>
  );

  if (!settings) {
    return frame(
      <>
        {pcSections}
        <p className={styles.loading}>{tr("asrSettingsPane.text")}</p>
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
      ? tr("asrSettingsPane.projectToggleNote")
      : featureNote(features, feature);
    const warned = Boolean(disabledReason) || featureWarns(features, feature);
    return (
      <Row
        // この文書だけの値は共通の値より優先するので、変えてあれば基本設定にも出す。
        basic={project != null}
        label={label}
        tip={
          note && (
            <InfoTip label={tr("asrSettingsPane.projectToggleLabel", { label })} tone={warned ? "warn" : "info"}>
              {note}
            </InfoTip>
          )
        }
        desc={
          project == null ? (
            tr("asrSettingsPane.projectToggleDesc")
          ) : (
            <>
              {tr("asrSettingsPane.projectToggleText", { value: effective ? tr("common.on") : tr("common.off") })}
              <button
                type="button"
                className={styles.link}
                onClick={() => setProject(setting, null)}
              >
                {tr("asrSettingsPane.projectToggleText2")}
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
      basic
      label={tr("asrSettingsPane.appToggleLabel", { label })}
      desc={
        key === "normalize"
          ? tr("asrSettingsPane.appToggleDesc")
          : key === "english"
            ? tr("asrSettingsPane.appToggleDesc2")
            : tr("asrSettingsPane.appToggleDesc3")
      }
      control={
        <Toggle
          checked={value}
          label={tr("asrSettingsPane.appToggleLabel2", { label })}
          disabled={key === "english" && Boolean(settings.englishUnavailable)}
          onChange={(v) => setApp({ [key]: v })}
        />
      }
    />
  );

  const activeProfiles = (voiceprints?.profiles ?? []).filter((p) => p.active);
  const knownIds = settings.knownSpeakers?.map((s) => s.id) ?? null;
  const hotwordsValue = hotwordsDraft ?? settings.hotwords.join("、");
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
        <Group title={tr("asrSettingsPane.recognitionTitle")}>
          <Row
            label={tr("asrSettingsPane.projectRecognitionModeLabel")}
            htmlFor="project-recognition-mode"
            desc={tr("asrSettingsPane.projectRecognitionModeDesc")}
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
                <option value="">{tr("asrSettingsPane.projectRecognitionModeText")}</option>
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
            tr("common.englishModel"),
            settings.projectEnglish,
            settings.effectiveEnglish,
            "englishModel",
            settings.englishUnavailable,
          )}
          {projectToggle(
            "normalize",
            tr("asrSettingsPane.normalizeProjectToggle"),
            settings.projectNormalize,
            settings.effectiveNormalize,
            "normalization",
          )}
        </Group>

        <Group title={tr("asrSettingsPane.speakersTitle")}>
          {projectToggle(
            "speakers",
            tr("common.speakerIdentification"),
            settings.projectSpeakers,
            settings.effectiveSpeakers,
            "diarization",
          )}
          <Row
            label={tr("asrSettingsPane.knownSpeakersLabel")}
            htmlFor="known-speakers"
            desc={tr("asrSettingsPane.knownSpeakersDesc")}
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
                <option value="">{tr("asrSettingsPane.knownSpeakersText")}</option>
                <option value="limited" disabled={activeProfiles.length === 0}>
                  {tr("asrSettingsPane.knownSpeakersText2")}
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
                        {tr("asrSettingsPane.knownSpeakersText3", { name: s.name })}
                      </span>
                    ))}
                </div>
              )
            }
          />
          <Row
            label={tr("asrSettingsPane.label")}
            tip={
              featureNote(features, "dictionaryLive") && (
                <InfoTip
                  label={tr("asrSettingsPane.label2")}
                  tone={featureWarns(features, "dictionaryLive") ? "warn" : "info"}
                >
                  {featureNote(features, "dictionaryLive")}
                </InfoTip>
              )
            }
            desc={
              settings.projectDictionaries.length === 0
                ? tr("asrSettingsPane.desc")
                : settings.projectDictionaries
                    .map((d) => `${d.name}${d.available ? "" : tr("asrSettingsPane.map")}`)
                    .join("、")
            }
            control={
              onOpenLibrary && (
                <div className={styles.links}>
                  <button
                    type="button"
                    className={styles.link}
                    onClick={() => onOpenLibrary("voiceprints")}
                  >
                    {tr("common.speakerLibrary")}
                  </button>
                  <button
                    type="button"
                    className={styles.link}
                    onClick={() => onOpenLibrary("dictionaries")}
                  >
                    {tr("common.dictionaryLibrary")}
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
        

        <Group title={tr("asrSettingsPane.title")}>
          <Row
            label={tr("asrSettingsPane.recognitionModeLabel")}
            htmlFor="recognition-mode"
            desc={RECOGNITION_MODE_HINTS[settings.recognitionMode]}
            tip={
              settings.recognitionModeNote && (
                <InfoTip label={tr("asrSettingsPane.recognitionModeLabel2")}>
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
            basic
            label={tr("asrSettingsPane.primaryLanguageLabel")}
            htmlFor="primary-language"
            desc={tr("asrSettingsPane.primaryLanguageDesc")}
            tip={
              languageWarns && (
                <InfoTip label={tr("asrSettingsPane.primaryLanguageLabel2")} tone="warn">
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
                    {l.unavailable ? tr("asrSettingsPane.primaryLanguageText", { label: l.label }) : l.label}
                  </option>
                ))}
              </select>
            }
          />
          {appToggle("english", tr("common.englishModel"), settings.english)}
          {appToggle("normalize", tr("asrSettingsPane.normalizeProjectToggle"), settings.normalize)}
        </Group>
      </Section>

      <Section category="speakers" defaultOpen={false}>
        

        <Group title={tr("asrSettingsPane.title")}>
          {appToggle("speakers", tr("common.speakerIdentification"), settings.speakers)}
          <Row
            basic
            label={tr("asrSettingsPane.hotwordsLabel")}
            htmlFor="hotwords"
            desc={tr("asrSettingsPane.hotwordsDesc")}
            tip={
              <InfoTip
                label={tr("asrSettingsPane.hotwordsLabel2")}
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
                  placeholder={tr("asrSettingsPane.hotwordsPlaceholder")}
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
                  {tr("asrSettingsPane.hotwordsText")}
                </button>
              </div>
            }
            below={
              settings.rejectedHotwords.length > 0 && (
                <span className={styles.warn}>
                  {tr("asrSettingsPane.hotwordsText2", { list: settings.rejectedHotwords.join("、") })}
                </span>
              )
            }
          />
          <Row
            label={tr("asrSettingsPane.label3")}
            desc={tr("asrSettingsPane.desc2")}
            tip={
              featureNote(features, "contextCorrection") && (
                <InfoTip
                  label={tr("asrSettingsPane.label4")}
                  tone={featureWarns(features, "contextCorrection") ? "warn" : "info"}
                >
                  {featureNote(features, "contextCorrection")}
                </InfoTip>
              )
            }
            control={
              <Toggle
                checked={settings.suggestTerms}
                label={tr("asrSettingsPane.label3")}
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
              {tr("asrSettingsPane.text2")}
            </span>
          }
        >
          <Found text={engineRows.map((r) => `${r.label} ${r.stateLabel}`).join(" ")}>
            <EngineDetails rows={engineRows} />
          </Found>
          <Row
            label={tr("asrSettingsPane.label5")}
            desc={tr("asrSettingsPane.desc3")}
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
    return <p className={styles.loading}>{tr("asrSettingsPane.saveSettingsText")}</p>;
  }
  return (
    <>
      <Row
        basic
        label={tr("asrSettingsPane.autosaveMinutesLabel")}
        htmlFor="autosave-minutes"
        desc={tr("asrSettingsPane.autosaveMinutesDesc")}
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
            <option value="">{tr("asrSettingsPane.autosaveMinutesText")}</option>
            {Array.from({ length: AUTOSAVE_MAX_MINUTES / MINUTES_STEP }, (_, i) => (i + 1) * MINUTES_STEP).map((m) => (
              <option key={m} value={m}>
                {tr("asrSettingsPane.autosaveMinutesText2", { m })}
              </option>
            ))}
          </select>
        }
      />
      <Row
        label={tr("asrSettingsPane.backupMinutesLabel")}
        htmlFor="backup-minutes"
        desc={tr("asrSettingsPane.backupMinutesDesc", {
          min: BACKUP_MIN_MINUTES,
          max: BACKUP_MAX_MINUTES,
          step: MINUTES_STEP,
        })}
        control={
          <span className={styles.unitInput}>
            <input
              id="backup-minutes"
              className={styles.number}
              type="number"
              min={BACKUP_MIN_MINUTES}
              max={BACKUP_MAX_MINUTES}
              step={MINUTES_STEP}
              value={shown}
              onChange={(e) => setIntervalDraft(e.target.value)}
              onBlur={commitInterval}
              onKeyDown={(e) => {
                if (e.key === "Enter") commitInterval();
              }}
            />
            <span className={styles.unit}>{tr("common.minutes")}</span>
          </span>
        }
      />
    </>
  );
}
