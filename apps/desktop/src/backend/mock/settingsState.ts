// ASR 設定・話者・辞書・機能成熟度の Mock 初期値（APP-12〜15）。
import type {
  AsrSettingsView,
  DictionaryTerm,
  DictionaryView,
  FeatureEntry,
  VoiceprintLibraryView,
} from "@desktop-asr/contract";

export function defaultFeatures(): FeatureEntry[] {
  return [
    { key: "normalization", state: { kind: "available" } },
    { key: "contextCorrection", state: { kind: "experimental" } },
    { key: "diarization", state: { kind: "available" } },
    { key: "voiceprint", state: { kind: "available" } },
    {
      key: "englishModel",
      state: { kind: "modelDependent" },
    },
    { key: "arrayMode", state: { kind: "unverified" } },
    { key: "hotwordsLive", state: { kind: "available" } },
    {
      key: "dictionaryLive",
      state: { kind: "unavailable", reason: "録音中は辞書の即時反映なし" },
    },
  ];
}

export function defaultAsrSettings(
  dictionaries: DictionaryView[],
): AsrSettingsView {
  const extra = dictionaries.filter((d) => !d.common);
  return {
    english: false,
    englishUnavailable: null,
    normalize: true,
    projectEnglish: null,
    projectNormalize: null,
    effectiveEnglish: false,
    effectiveNormalize: true,
    projectDictionaries: extra.slice(0, 1).map((d) => ({
      id: d.id,
      name: d.name,
      available: true,
    })),
    speakers: true,
    projectSpeakers: null,
    effectiveSpeakers: true,
    knownSpeakers: null,
    suggestTerms: true,
    livePartials: false,
    editorName: "",
    defaultEditorName: "プレビュー",
    recordChanges: true,
    recognitionMode: "auto",
    recognitionModeNote: null,
    inputModeUsed: null,
    projectRecognitionMode: null,
    effectiveRecognitionMode: "auto",
    primaryLanguage: "ja",
    languages: [
      { code: "ja", label: "日本語", unavailable: null },
      {
        code: "en",
        label: "英語",
        unavailable:
          "英語は追加の言語として認識します（英語認識）。主モデルは日本語だけを同梱しています。",
      },
    ],
    hotwords: ["議事録", "見積"],
    rejectedHotwords: [],
    engine: { kind: "applied" },
    hotwordsApply: { kind: "applied" },
    storageProblem: null,
  };
}

export function defaultDictionaries(): DictionaryView[] {
  return [
    { id: "dict-common", name: "共通辞書", common: true, termCount: 2 },
    { id: "dict-extra", name: "社内用語", common: false, termCount: 2 },
  ];
}

export function defaultDictionaryTerms(): Map<string, DictionaryTerm[]> {
  return new Map([
    [
      "dict-common",
      [
        {
          term: "株式会社",
          reading: "かぶしきがいしゃ",
          aliases: ["(株)"],
          boost: null,
          category: "組織",
        },
        {
          term: "御中",
          reading: "おんちゅう",
          aliases: [],
          boost: 2,
          category: "敬称",
        },
      ],
    ],
    [
      "dict-extra",
      [
        {
          term: "デスクトップASR",
          reading: "ですくとっぷえーえすあーる",
          aliases: ["ASRアプリ"],
          boost: 5,
          category: "製品名",
        },
        {
          term: "見積書",
          reading: "みつもりしょ",
          aliases: ["見積り書"],
          boost: null,
          category: null,
        },
      ],
    ],
  ]);
}

export function defaultVoiceprints(): VoiceprintLibraryView {
  return {
    state: { kind: "ready" },
    working: false,
    profiles: [
      {
        id: "vp-001",
        displayName: "田中",
        samples: 4,
        seconds: 12,
        active: true,
      },
      {
        id: "vp-002",
        displayName: "佐藤",
        samples: 2,
        seconds: 6,
        active: false,
      },
    ],
    backups: [
      {
        id: "vpb-001",
        createdAt: "2026-12-05T09:00:00.000Z",
        kind: "passphrase",
        profiles: 2,
      },
    ],
  };
}

export function recomputeEffective(settings: AsrSettingsView): AsrSettingsView {
  const effectiveEnglish =
    settings.englishUnavailable != null
      ? false
      : (settings.projectEnglish ?? settings.english);
  const effectiveNormalize = settings.projectNormalize ?? settings.normalize;
  const effectiveSpeakers = settings.projectSpeakers ?? settings.speakers;
  const effectiveRecognitionMode =
    settings.projectRecognitionMode ?? settings.recognitionMode;
  return {
    ...settings,
    effectiveRecognitionMode,
    recognitionModeNote:
      effectiveRecognitionMode === "separate"
        ? "チャンネルごとに 1 人の話者として認識します。1 チャンネルの音声は mix と同じ結果になります。"
        : null,
    effectiveEnglish,
    effectiveNormalize,
    effectiveSpeakers,
  };
}

/** Mock の変更履歴の設定（`SetChangeHistorySettings` で変わる）。 */
let editorName = "";
let recordChanges = true;
export function getMockEditorName(): string {
  return editorName || "プレビュー";
}
/** 設定で決めた名前そのもの（未設定は空）。 */
export function getMockConfiguredEditorName(): string {
  return editorName;
}
export function mockRecordChanges(): boolean {
  return recordChanges;
}
export function setMockChangeHistory(name: string | null, record: boolean | null) {
  if (name !== null) editorName = name.trim();
  if (record !== null) recordChanges = record;
}
