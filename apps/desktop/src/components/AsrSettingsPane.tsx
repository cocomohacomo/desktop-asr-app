import type {
  AsrSettingsView,
  Command,
  FeatureEntry,
  FeatureKey,
  VoiceprintLibraryView,
} from "@desktop-asr/contract";
import { useState } from "react";
import { Button } from "./Button.tsx";
import styles from "./AsrSettingsPane.module.css";

export interface AsrSettingsPaneProps {
  settings: AsrSettingsView | null;
  features: FeatureEntry[];
  voiceprints?: VoiceprintLibraryView | null;
  onCommand: (command: Command) => Promise<unknown>;
}

function featureLabel(features: FeatureEntry[], key: FeatureKey): string {
  const entry = features.find((f) => f.key === key);
  if (!entry) return "—";
  switch (entry.state.kind) {
    case "available":
      return "available";
    case "experimental":
      return "experimental";
    case "modelDependent":
      return "modelDependent";
    case "unverified":
      return "unverified";
    case "unavailable":
      return `unavailable: ${entry.state.reason}`;
  }
}

function applyLabel(
  apply: AsrSettingsView["engine"],
): string {
  switch (apply.kind) {
    case "applied":
      return "適用済み";
    case "waitingForIdle":
      return "アイドル待ち";
    case "applying":
      return "適用中";
    case "failed":
      return `失敗: ${apply.reason}`;
  }
}

function scopeText(
  project: boolean | null,
  app: boolean,
  effective: boolean,
): string {
  const source = project == null ? "共通既定" : "プロジェクト上書き";
  return `${source} · 実効 ${effective ? "オン" : "オフ"} · 共通 ${app ? "オン" : "オフ"}`;
}

/** Right / AsrSettings（APP-15）。 */
export function AsrSettingsPane({
  settings,
  features,
  voiceprints = null,
  onCommand,
}: AsrSettingsPaneProps) {
  const [hotwordsDraft, setHotwordsDraft] = useState("");
  if (!settings) {
    return (
      <aside className={styles.pane} aria-label="ASR設定">
        <div className={styles.header}>ASR 設定</div>
        <div className={styles.body}>
          <p className={styles.note}>設定を読み込み中…</p>
        </div>
      </aside>
    );
  }

  const setApp = (
    patch: Partial<{
      english: boolean | null;
      normalize: boolean | null;
      speakers: boolean | null;
      suggestTerms: boolean | null;
    }>,
  ) =>
    void onCommand({
      type: "SetAsrSettings",
      english: patch.english ?? null,
      normalize: patch.normalize ?? null,
      speakers: patch.speakers ?? null,
      suggestTerms: patch.suggestTerms ?? null,
    });

  return (
    <aside className={styles.pane} aria-label="ASR設定" tabIndex={0}>
      <div className={styles.header}>ASR 設定</div>
      <div className={styles.body}>
        {settings.storageProblem && (
          <p className={styles.warn}>{settings.storageProblem}</p>
        )}

        <div className={styles.row}>
          <span className={styles.label}>正文化</span>
          <span className={styles.scope}>
            {scopeText(
              settings.projectNormalize,
              settings.normalize,
              settings.effectiveNormalize,
            )}{" "}
            · {featureLabel(features, "normalization")}
          </span>
          <div className={styles.controls}>
            <Button
              onClick={() => setApp({ normalize: !settings.normalize })}
            >
              共通を{settings.normalize ? "オフ" : "オン"}
            </Button>
            <Button
              onClick={() =>
                void onCommand({
                  type: "SetProjectAsrSetting",
                  setting: "normalize",
                  value:
                    settings.projectNormalize == null
                      ? !settings.normalize
                      : null,
                })
              }
            >
              {settings.projectNormalize == null
                ? "プロジェクト上書き"
                : "上書き解除"}
            </Button>
          </div>
        </div>

        <div className={styles.row}>
          <span className={styles.label}>英語モデル</span>
          <span
            className={styles.scope}
            title={settings.englishUnavailable ?? undefined}
          >
            {scopeText(
              settings.projectEnglish,
              settings.english,
              settings.effectiveEnglish,
            )}{" "}
            · {featureLabel(features, "englishModel")}
            {settings.englishUnavailable ? " · 未導入（任意）" : ""}
          </span>
          <div className={styles.controls}>
            <Button
              disabled={Boolean(settings.englishUnavailable)}
              onClick={() => setApp({ english: !settings.english })}
            >
              共通を{settings.english ? "オフ" : "オン"}
            </Button>
            <Button
              onClick={() =>
                void onCommand({
                  type: "SetProjectAsrSetting",
                  setting: "english",
                  value:
                    settings.projectEnglish == null
                      ? !settings.english
                      : null,
                })
              }
            >
              {settings.projectEnglish == null
                ? "プロジェクト上書き"
                : "上書き解除"}
            </Button>
          </div>
        </div>

        <div className={styles.row}>
          <span className={styles.label}>話者識別</span>
          <span className={styles.scope}>
            {scopeText(
              settings.projectSpeakers,
              settings.speakers,
              settings.effectiveSpeakers,
            )}{" "}
            · {featureLabel(features, "diarization")}
          </span>
          <div className={styles.controls}>
            <Button onClick={() => setApp({ speakers: !settings.speakers })}>
              共通を{settings.speakers ? "オフ" : "オン"}
            </Button>
            <Button
              onClick={() =>
                void onCommand({
                  type: "SetProjectAsrSetting",
                  setting: "speakers",
                  value:
                    settings.projectSpeakers == null
                      ? !settings.speakers
                      : null,
                })
              }
            >
              {settings.projectSpeakers == null
                ? "プロジェクト上書き"
                : "上書き解除"}
            </Button>
          </div>
        </div>

        <div className={styles.row}>
          <span className={styles.label}>用語候補</span>
          <span className={styles.scope}>
            {settings.suggestTerms ? "オン" : "オフ"} ·{" "}
            {featureLabel(features, "contextCorrection")}
          </span>
          <div className={styles.controls}>
            <Button
              onClick={() =>
                setApp({ suggestTerms: !settings.suggestTerms })
              }
            >
              {settings.suggestTerms ? "オフにする" : "オンにする"}
            </Button>
          </div>
        </div>

        <div className={styles.row}>
          <span className={styles.label}>追加辞書</span>
          <span className={styles.scope}>
            {settings.projectDictionaries.length === 0
              ? "未選択"
              : settings.projectDictionaries
                  .map((d) => `${d.name}${d.available ? "" : "（不在）"}`)
                  .join(" / ")}{" "}
            · {featureLabel(features, "dictionaryLive")}
          </span>
        </div>

        <div className={styles.row}>
          <span className={styles.label}>認識する登録話者</span>
          <span className={styles.scope}>
            {settings.knownSpeakers == null
              ? "限定しない"
              : settings.knownSpeakers
                  .map((s) => `${s.name}${s.available ? "" : "（不在）"}`)
                  .join(" / ") || "なし"}{" "}
            · {featureLabel(features, "diarization")}
          </span>
          <div className={styles.controls}>
            <Button
              onClick={() =>
                void onCommand({
                  type: "SetProjectKnownSpeakers",
                  profileIds: null,
                })
              }
            >
              限定解除
            </Button>
            {(voiceprints?.profiles ?? [])
              .filter((p) => p.active)
              .map((profile) => {
                const selected = settings.knownSpeakers?.some(
                  (s) => s.id === profile.id,
                );
                return (
                  <Button
                    key={profile.id}
                    variant={selected ? "primary" : "default"}
                    onClick={() => {
                      const current =
                        settings.knownSpeakers?.map((s) => s.id) ?? [];
                      const next = selected
                        ? current.filter((id) => id !== profile.id)
                        : [...current, profile.id];
                      void onCommand({
                        type: "SetProjectKnownSpeakers",
                        profileIds: next,
                      }).then((result) => {
                        if (
                          result &&
                          typeof result === "object" &&
                          "status" in result &&
                          result.status === "rejected" &&
                          "code" in result &&
                          result.code === "UnknownVoiceprint"
                        ) {
                          void onCommand({ type: "RefreshVoiceprints" });
                        }
                      });
                    }}
                  >
                    {profile.displayName}
                  </Button>
                );
              })}
          </div>
        </div>

        <div className={styles.row}>
          <span className={styles.label}>ホットワード</span>
          <span className={styles.scope}>
            {settings.hotwords.join("、") || "なし"} · 反映{" "}
            {applyLabel(settings.hotwordsApply)} ·{" "}
            {featureLabel(features, "hotwordsLive")}
          </span>
          {settings.rejectedHotwords.length > 0 && (
            <span className={styles.warn}>
              未採用: {settings.rejectedHotwords.join("、")}
            </span>
          )}
          <div className={styles.controls}>
            <input
              className={styles.input}
              value={hotwordsDraft}
              placeholder="カンマ区切りで入力"
              onChange={(e) => setHotwordsDraft(e.target.value)}
            />
            <Button
              variant="primary"
              onClick={() => {
                const terms = hotwordsDraft
                  .split(/[,、]/)
                  .map((t) => t.trim())
                  .filter(Boolean);
                void onCommand({ type: "SetHotwords", terms });
              }}
            >
              適用
            </Button>
          </div>
        </div>

        <p className={styles.note}>
          エンジン反映: {applyLabel(settings.engine)}。値 / スコープ /
          反映時期 / FeatureState を表示。
        </p>
      </div>
    </aside>
  );
}
