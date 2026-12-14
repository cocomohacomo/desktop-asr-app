import type {
  CommandResult,
  AsrSettingsView,
  Command,
  FeatureEntry,
  FeatureKey,
  StatusView,
  RecognitionMode,
  VoiceprintLibraryView,
} from "@desktop-asr/contract";
import {
  ChevronDown,
  ChevronRight,
  Info,
  PanelRightClose,
  SlidersHorizontal,
} from "lucide-react";
import { useState, type ReactNode } from "react";
import { engineDetails } from "../app/engineDetails.ts";
import {
  MAX_SEGMENT_GAP,
  MIN_SEGMENT_GAP,
  clampSegmentGap,
} from "../app/segmentGap.ts";
import { DEFAULT_PARTIAL_RATE, PARTIAL_RATES } from "../app/typewriter.ts";
import { Button } from "./Button.tsx";
import { EngineDetails } from "./EngineDetails.tsx";
import { IconButton } from "./IconButton.tsx";
import { Toggle } from "./Toggle.tsx";
import { inputModeUsedText } from "../app/inputModeUsed.ts";
import { useShortcutHint } from "../app/shortcutHints.tsx";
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
  segmentGap?: number;
  onSegmentGap?: (gap: number) => void;
  onCommand: (command: Command) => Promise<CommandResult>;
  onCollapse?: () => void;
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

function Section({
  title,
  defaultOpen,
  children,
}: {
  title: string;
  defaultOpen: boolean;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(defaultOpen);
  const Chevron = open ? ChevronDown : ChevronRight;
  return (
    <section className={styles.section}>
      <button
        type="button"
        className={styles.sectionHeader}
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
      >
        <Chevron size={14} aria-hidden="true" />
        {title}
      </button>
      {open && <div className={styles.sectionBody}>{children}</div>}
    </section>
  );
}

/** Right / AsrSettings（APP-01 / APP-15）: アプリ共通・このプロジェクト・詳細設定（C2）。 */
export function AsrSettingsPane({
  settings,
  features,
  voiceprints = null,
  status = null,
  partialRate,
  onPartialRate,
  segmentGap,
  onSegmentGap,
  onCommand,
  onCollapse,
}: AsrSettingsPaneProps) {
  const closeHint = useShortcutHint("右ペインを閉じる", "toggleRight");
  const [hotwordsDraft, setHotwordsDraft] = useState<string | null>(null);

  const header = (
    <div className={styles.header}>
      <h2 className={styles.title}>認識設定</h2>
      {onCollapse && (
        <IconButton
          icon={PanelRightClose}
          label={closeHint}
          onClick={onCollapse}
        />
      )}
    </div>
  );

  if (!settings) {
    return (
      <aside className={styles.pane} aria-label="認識設定">
        {header}
        <div className={styles.body}>
          <p className={styles.note}>設定を読み込み中…</p>
        </div>
      </aside>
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
          <span className={styles.label}>{label}</span>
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
          {note && (
            <span
              className={warned ? styles.feature : styles.featureQuiet}
              title={disabledReason ?? undefined}
            >
              {note}
            </span>
          )}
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
    <aside className={styles.pane} aria-label="認識設定">
      {header}
      <div className={styles.body}>
        {settings.storageProblem && (
          <p className={styles.warn}>{settings.storageProblem}</p>
        )}

        <Section
          title="エンジンの状態"
          defaultOpen={engineRows.some((r) => r.tone === "limited")}
        >
          <EngineDetails rows={engineRows} />
        </Section>

        {(onPartialRate || onSegmentGap) && (
          <Section title="表示" defaultOpen={false}>
            {segmentGap != null && onSegmentGap && (
              <div className={styles.field}>
                <div className={styles.fieldHead}>
                  <label className={styles.label} htmlFor="segment-gap">
                    セグメントの間隔
                  </label>
                  <span className={styles.scope}>この PC</span>
                </div>
                <span className={styles.gapRow}>
                  <input
                    id="segment-gap"
                    className={styles.input}
                    type="number"
                    min={MIN_SEGMENT_GAP}
                    max={MAX_SEGMENT_GAP}
                    step={1}
                    value={segmentGap}
                    onChange={(e) => {
                      if (e.target.value.trim() === "") return;
                      onSegmentGap(clampSegmentGap(Number(e.target.value)));
                    }}
                  />
                  <span className={styles.scope}>px（既定 0）</span>
                </span>
              </div>
            )}
            {partialRate != null && onPartialRate && (
              <div className={styles.field}>
                <div className={styles.fieldHead}>
                  <label className={styles.label} htmlFor="partial-rate">
                    認識途中の文字送り
                  </label>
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
                <span className={styles.scope}>
                  表示の演出だけで、確定の速さは変わりません。遅れすぎたら追いつきます。
                </span>
              </div>
            )}
          </Section>
        )}

        <Section title="アプリ共通（すべてのプロジェクト）" defaultOpen>
          <div className={styles.field}>
            <div className={styles.fieldHead}>
              <label className={styles.label} htmlFor="recognition-mode">
                認識モード
              </label>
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
            <span className={styles.scope}>
              {RECOGNITION_MODE_HINTS[settings.recognitionMode]}
            </span>
            {settings.recognitionModeNote && (
              <span className={styles.scope}>
                {settings.recognitionModeNote}
              </span>
            )}
            {inputModeUsedText(settings.inputModeUsed) && (
              <span className={styles.scope} data-testid="input-mode-used">
                {inputModeUsedText(settings.inputModeUsed)}
              </span>
            )}
          </div>

          <div className={styles.field}>
            <div className={styles.fieldHead}>
              <label className={styles.label} htmlFor="primary-language">
                主言語
              </label>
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
            <span className={styles.scope}>
              言語の判定が不確かな発話はこの言語で認識します。
            </span>
            {settings.languages
              .filter((l) => l.unavailable)
              .map((l) => (
                <span key={l.code} className={styles.feature}>
                  {l.label}: {l.unavailable}
                </span>
              ))}
          </div>
        </Section>

        <Section title="このプロジェクト" defaultOpen>
          <div className={styles.field}>
            <div className={styles.fieldHead}>
              <label
                className={styles.label}
                htmlFor="project-recognition-mode"
              >
                認識モード
              </label>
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
            <span className={styles.scope}>
              このプロジェクトのライブ・ファイル認識で使います（.vdoc に保存）。
            </span>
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
            "speakers",
            "話者識別",
            settings.projectSpeakers,
            settings.effectiveSpeakers,
            "diarization",
          )}
          {projectToggle(
            "normalize",
            "正文化",
            settings.projectNormalize,
            settings.effectiveNormalize,
            "normalization",
          )}

          <div className={styles.field}>
            <div className={styles.fieldHead}>
              <span className={styles.label}>追加辞書</span>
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
            {featureNote(features, "dictionaryLive") && (
              <span
                className={
                  featureWarns(features, "dictionaryLive")
                    ? styles.feature
                    : styles.featureQuiet
                }
              >
                {featureNote(features, "dictionaryLive")}
              </span>
            )}
          </div>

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
        </Section>

        <Section title="詳細設定（アプリ共通）" defaultOpen={false}>
          <div className={styles.field}>
            <label className={styles.label} htmlFor="hotwords">
              ホットワード
            </label>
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
            <span className={styles.scope}>
              {applyLabel(settings.hotwordsApply)}
              {featureNote(features, "hotwordsLive")
                ? `・${featureNote(features, "hotwordsLive")}`
                : ""}
            </span>
            {settings.rejectedHotwords.length > 0 && (
              <span className={styles.warn}>
                使えなかった語: {settings.rejectedHotwords.join("、")}
              </span>
            )}
          </div>

          <div className={styles.toggleRow}>
            <div className={styles.toggleText}>
              <span className={styles.label}>用語の候補を出す</span>
              <span className={styles.scope}>共通既定</span>
              {featureNote(features, "contextCorrection") && (
                <span
                  className={
                    featureWarns(features, "contextCorrection")
                      ? styles.feature
                      : styles.featureQuiet
                  }
                >
                  {featureNote(features, "contextCorrection")}
                </span>
              )}
            </div>
            <Toggle
              checked={settings.suggestTerms}
              label="用語の候補を出す"
              onChange={(value) => setApp({ suggestTerms: value })}
            />
          </div>

          <p className={styles.subhead}>
            <SlidersHorizontal size={12} aria-hidden="true" />
            共通既定（新しいプロジェクトにも使う）
          </p>
          {(
            [
              ["english", "英語モデル", settings.english],
              ["speakers", "話者識別", settings.speakers],
              ["normalize", "正文化", settings.normalize],
            ] as const
          ).map(([key, label, value]) => (
            <div key={key} className={styles.toggleRow}>
              <span className={styles.label}>{label}</span>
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
        </Section>
      </div>
      <div className={styles.footer}>
        <span className={styles.footerLine}>
          <Info size={12} aria-hidden="true" />
          設定変更は自動保存
        </span>
        <span>原則、次の認識開始時に適用</span>
      </div>
    </aside>
  );
}
