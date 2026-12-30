import type {
  AsrSettingsView,
  FeatureEntry,
  FeatureKey,
  StatusView,
  VoiceprintLibraryView,
} from "@desktop-asr/contract";
import { tr } from "../i18n.ts";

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
  normalization: tr("common.normalization"),
  contextCorrection: tr("engineDetails.featureLabelsContextCorrection"),
  diarization: tr("common.speakerIdentification"),
  voiceprint: tr("engineDetails.featureLabelsVoiceprint"),
  englishModel: tr("common.englishModel"),
  arrayMode: tr("engineDetails.featureLabelsArrayMode"),
  hotwordsLive: tr("engineDetails.featureLabelsHotwordsLive"),
  dictionaryLive: tr("engineDetails.featureLabelsDictionaryLive"),
};

/** 機能が使えないときの解除条件。 */
const FEATURE_REMEDIES: Record<FeatureKey, string> = {
  normalization: tr("engineDetails.featureRemediesNormalization"),
  contextCorrection: tr("engineDetails.featureRemediesContextCorrection"),
  diarization: tr("engineDetails.featureRemediesDiarization"),
  voiceprint: tr("engineDetails.featureRemediesVoiceprint"),
  englishModel: tr("engineDetails.featureRemediesEnglishModel"),
  arrayMode: tr("engineDetails.featureRemediesArrayMode"),
  hotwordsLive: tr("engineDetails.featureRemediesHotwordsLive"),
  dictionaryLive: tr("engineDetails.featureRemediesHotwordsLive"),
};

/** 録音・ファイルの文字起こしと再認識は、同じエンジンで行う（一括処理だけが別のエンジンを使う）。 */
const LIVE_LABEL = tr("engineDetails.liveLabel");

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
        stateLabel: tr("engineDetails.preparingStateLabel"),
        detail: tr("engineDetails.preparingDetail"),
        tone: "busy",
      };
    case "error":
      return {
        label: LIVE_LABEL,
        stateLabel: tr("engineDetails.errorStateLabel"),
        detail:
          failed ??
          status.issues.find((i) => i.code === "asrUnavailable")?.message ??
          tr("engineDetails.errorDetail"),
        remedy: tr("engineDetails.errorRemedy"),
        tone: "limited",
      };
    case "ready":
      return {
        label: LIVE_LABEL,
        stateLabel: tr("engineDetails.readyStateLabel"),
        detail: failed
          ? tr("engineDetails.readyDetail", { failed })
          : undefined,
        remedy: failed ? tr("engineDetails.readyRemedy") : undefined,
        tone: failed ? "limited" : "ok",
      };
  }
}

/**
 * 別に読み込んだエンジンの状態。読み込んでいなければ出さない（StatusBar と同じ）。
 * 「未読み込み」と並べると、ファイルの文字起こしが使えないように見える。
 */
function offlineRow(status: StatusView): EngineDetailRow | null {
  const label = tr("engineDetails.offlineRowLabel");
  switch (status.engines.offline) {
    case "released":
      return null;
    case "loading":
      return { label, stateLabel: tr("engineDetails.loadingStateLabel"), tone: "busy" };
    case "ready":
      return { label, stateLabel: tr("engineDetails.readyStateLabel"), tone: "ok" };
    case "busy":
      return {
        label,
        stateLabel: tr("engineDetails.busyStateLabel"),
        detail: tr("engineDetails.busyDetail"),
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
    rows.push({ label, stateLabel: tr("engineDetails.limitedStateLabel"), detail, remedy, tone: "limited" });
  };
  for (const key of status.limitedByMemory) {
    limited(
      FEATURE_LABELS[key],
      tr("engineDetails.limited"),
      tr("engineDetails.limited2"),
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
      tr("engineDetails.featureRemediesEnglishModel"),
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
        ? tr("engineDetails.limited3")
        : tr("engineDetails.featureRemediesVoiceprint"),
    );
  }
  return rows;
}
