import { t } from "../locales/index.ts";
import type {
  AsrSettingsView,
  FeatureEntry,
  FeatureKey,
  StatusView,
  VoiceprintLibraryView,
} from "@desktop-asr/contract";

/** エンジンの状態の 1 行（UX-14）。 */
export interface EngineDetailRow {
  label: string;
  stateLabel: string;
  /** 何が起きている・何ができないか。 */
  detail?: string;
  /** 制限を解く条件。 */
  remedy?: string;
  /** ok: 使える（緑）、idle: 待機（黄）、busy: 準備・処理中（黄）、limited: 制限・使えない（赤）。 */
  tone: "ok" | "idle" | "busy" | "limited";
}

export const FEATURE_LABELS: Record<FeatureKey, string> = {
  normalization: t("common.textNormalization"),
  contextCorrection: t("engineDetails.featureLabelsContextCorrection"),
  diarization: t("common.speakerIdentification"),
  voiceprint: t("engineDetails.featureLabelsVoiceprint"),
  englishModel: t("common.englishModel"),
  arrayMode: t("engineDetails.featureLabelsArrayMode"),
  hotwordsLive: t("engineDetails.featureLabelsHotwordsLive"),
  dictionaryLive: t("engineDetails.featureLabelsDictionaryLive"),
};

/** 機能が使えないときの解除条件。 */
const FEATURE_REMEDIES: Record<FeatureKey, string> = {
  normalization: t("engineDetails.featureRemediesNormalization"),
  contextCorrection: t("engineDetails.featureRemediesContextCorrection"),
  diarization: t("engineDetails.featureRemediesDiarization"),
  voiceprint: t("engineDetails.featureRemediesVoiceprint"),
  englishModel: t("engineDetails.featureRemediesEnglishModel"),
  arrayMode: t("engineDetails.featureRemediesArrayMode"),
  hotwordsLive: t("engineDetails.featureRemediesHotwordsLive"),
  dictionaryLive: t("engineDetails.featureRemediesHotwordsLive"),
};

/** 録音・ファイルの文字起こしと再認識は、同じエンジンで行う（一括処理だけが別のエンジンを使う）。 */
const LIVE_LABEL = t("engineDetails.liveLabel");

function liveRow(
  status: StatusView,
  settings: AsrSettingsView | null,
): EngineDetailRow {
  const failed =
    settings?.engine.kind === "failed" ? settings.engine.reason : null;
  switch (status.engines.live) {
    case "preparing":
      return {
        label: LIVE_LABEL,
        stateLabel: t("engineDetails.preparingStateLabel"),
        detail: t("engineDetails.preparingDetail"),
        tone: "busy",
      };
    case "error":
      return {
        label: LIVE_LABEL,
        stateLabel: t("engineDetails.errorStateLabel"),
        detail:
          failed ??
          status.issues.find((i) => i.code === "asrUnavailable")?.message ??
          t("engineDetails.errorDetail"),
        remedy: t("engineDetails.errorRemedy"),
        tone: "limited",
      };
    case "ready":
      return {
        label: LIVE_LABEL,
        stateLabel: t("engineDetails.readyStateLabel"),
        detail: failed
          ? t("engineDetails.readyDetail", { failed })
          : undefined,
        remedy: failed ? t("engineDetails.readyRemedy") : undefined,
        tone: failed ? "limited" : "ok",
      };
  }
}

/**
 * 別に読み込んだエンジンの状態。読み込んでいなければ出さない（StatusBar と同じ）。
 * 「未読み込み」と並べると、ファイルの文字起こしが使えないように見える。
 */
function offlineRow(status: StatusView): EngineDetailRow | null {
  const label = t("engineDetails.offlineRowLabel");
  switch (status.engines.offline) {
    case "released":
      return null;
    case "loading":
      return { label, stateLabel: t("engineDetails.loadingStateLabel"), tone: "busy" };
    case "ready":
      return { label, stateLabel: t("engineDetails.readyStateLabel"), tone: "ok" };
    case "busy":
      return {
        label,
        stateLabel: t("engineDetails.busyStateLabel"),
        detail: t("engineDetails.busyDetail"),
        tone: "busy",
      };
  }
}

/**
 * 認識エンジンの状態と、制限中の機能を理由・解除条件つきで並べる。
 * 制限はメモリ不足（`limitedByMemory`）、機能の状態（`unavailable`）、英語モデル、声紋ストアから集める。
 */
export function engineDetails(
  status: StatusView | null,
  settings: AsrSettingsView | null,
  features: readonly FeatureEntry[],
  voiceprints: VoiceprintLibraryView | null | undefined,
): EngineDetailRow[] {
  if (!status) return [];
  const rows = [liveRow(status, settings)];
  const offline = offlineRow(status);
  if (offline) rows.push(offline);
  const seen = new Set<string>();
  const limited = (label: string, detail: string, remedy: string) => {
    if (seen.has(label)) return;
    seen.add(label);
    rows.push({ label, stateLabel: t("engineDetails.limitedStateLabel"), detail, remedy, tone: "limited" });
  };
  for (const key of status.limitedByMemory) {
    limited(
      FEATURE_LABELS[key],
      t("engineDetails.memoryImpact"),
      t("engineDetails.memoryNext"),
    );
  }
  for (const f of features) {
    if (f.state.kind === "unavailable") {
      limited(FEATURE_LABELS[f.key], f.state.reason, FEATURE_REMEDIES[f.key]);
    }
  }
  if (settings?.englishUnavailable) {
    limited(
      FEATURE_LABELS.englishModel,
      settings.englishUnavailable,
      t("engineDetails.featureRemediesEnglishModel"),
    );
  }
  const store = voiceprints?.state;
  if (
    store &&
    (store.kind === "unavailable" || store.kind === "accessDenied")
  ) {
    limited(
      FEATURE_LABELS.voiceprint,
      store.reason,
      store.kind === "accessDenied"
        ? t("engineDetails.voiceprintKeyNext")
        : t("engineDetails.featureRemediesVoiceprint"),
    );
  }
  return rows;
}
