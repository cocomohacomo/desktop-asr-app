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
  normalization: "正文化",
  contextCorrection: "文脈補正",
  diarization: "話者識別",
  voiceprint: "声紋",
  englishModel: "英語モデル",
  arrayMode: "音源分離",
  hotwordsLive: "ホットワード即時反映",
  dictionaryLive: "辞書即時反映",
};

/** 機能が使えないときの解除条件。 */
const FEATURE_REMEDIES: Record<FeatureKey, string> = {
  normalization: "正文化のモデルを導入すると使えます。",
  contextCorrection: "対応する認識ライブラリで使えるようになります。",
  diarization: "話者識別のモデルを導入すると使えます。",
  voiceprint: "話者ライブラリで声紋ストアの状態を確かめてください。",
  englishModel: "英語モデルは同梱しています。見つからないときはアプリを入れ直してください。",
  arrayMode: "対応する 2 チャンネルのマイクアレイの入力で使えます。",
  hotwordsLive: "録音・認識が終わると反映します。",
  dictionaryLive: "録音・認識が終わると反映します。",
};

/** 録音・ファイルの文字起こしと再認識は、同じエンジンで行う（一括処理だけが別のエンジンを使う）。 */
const LIVE_LABEL = "音声認識（録音・ファイル・再認識）";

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
        stateLabel: "準備中",
        detail: "モデルを読み込んでいます。",
        tone: "busy",
      };
    case "error":
      return {
        label: LIVE_LABEL,
        stateLabel: "使えません",
        detail:
          failed ??
          status.issues.find((i) => i.code === "asrUnavailable")?.message ??
          "認識エンジンを起動できません。録音・編集・保存は使えます。",
        remedy: "認識設定を見直すか、アプリを再起動してください。",
        tone: "limited",
      };
    case "ready":
      return {
        label: LIVE_LABEL,
        stateLabel: "使えます",
        detail: failed
          ? `新しい設定を反映できず、前の設定で動いています: ${failed}`
          : undefined,
        remedy: failed ? "認識設定を見直してください。" : undefined,
        tone: failed ? "limited" : "ok",
      };
  }
}

/**
 * 別に読み込んだエンジンの状態。読み込んでいなければ出さない（StatusBar と同じ）。
 * 「未読み込み」と並べると、ファイルの文字起こしが使えないように見える。
 */
function offlineRow(status: StatusView): EngineDetailRow | null {
  const label = "再認識エンジン";
  switch (status.engines.offline) {
    case "released":
      return null;
    case "loading":
      return { label, stateLabel: "読み込み中", tone: "busy" };
    case "ready":
      return { label, stateLabel: "使えます", tone: "ok" };
    case "busy":
      return {
        label,
        stateLabel: "処理中",
        detail: "終わるまで次の再認識・一括処理は待ちます。",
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
    rows.push({ label, stateLabel: "制限中", detail, remedy, tone: "limited" });
  };
  for (const key of status.limitedByMemory) {
    limited(
      FEATURE_LABELS[key],
      "メモリが足りないため止めています。",
      "ほかのアプリを閉じてメモリを空けると、次の認識の開始時に使えるようになります。",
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
      "英語モデルは同梱しています。見つからないときはアプリを入れ直してください。",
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
        ? "この PC のバックアップから戻すか、パスフレーズ用のバックアップを取り込んでください。"
        : "話者ライブラリで声紋ストアの状態を確かめてください。",
    );
  }
  return rows;
}
