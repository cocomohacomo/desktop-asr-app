import { mockWriteFile } from "./mockFs.ts";
// ASR 設定・話者・辞書の Mock 操作（APP-12〜15）。
import type {
  KeyBinding,
  AsrSettingsView,
  Command,
  CommandResult,
  CoreEvent,
  DictionaryTerm,
  DictionaryView,
  FeatureEntry,
  VoiceprintLibraryView,
} from "@desktop-asr/contract";
import {
  getMockConfiguredEditorName,
  mockRecordChanges,
  setMockChangeHistory,
  defaultAsrSettings,
  defaultDictionaries,
  defaultDictionaryTerms,
  defaultFeatures,
  defaultVoiceprints,
  recomputeEffective,
} from "./settingsState.ts";
import { mergeTerms, parseCsvTerms } from "../../app/dictionaryCsv.ts";

export interface SettingsBundle {
  asr: AsrSettingsView;
  voiceprints: VoiceprintLibraryView;
  dictionaries: DictionaryView[];
  terms: Map<string, DictionaryTerm[]>;
  /** 辞書ごとの登録カテゴリ（語が無くても残す分類）。 */
  categories: Map<string, string[]>;
  features: FeatureEntry[];
  nextVpSerial: number;
  nextDictSerial: number;
  keyBindings: KeyBinding[];
}

export function initialSettingsBundle(): SettingsBundle {
  const dictionaries = defaultDictionaries();
  return {
    asr: defaultAsrSettings(dictionaries),
    voiceprints: defaultVoiceprints(),
    dictionaries,
    terms: defaultDictionaryTerms(),
    categories: new Map(),
    features: defaultFeatures(),
    nextVpSerial: 3,
    nextDictSerial: 3,
    keyBindings: [],
  };
}

export function settingsSnapshotEvents(bundle: SettingsBundle): CoreEvent[] {
  return [
    { type: "AsrSettingsChanged", settings: structuredClone(bundle.asr) },
    {
      type: "VoiceprintsChanged",
      voiceprints: structuredClone(bundle.voiceprints),
    },
    {
      type: "DictionariesChanged",
      dictionaries: structuredClone(bundle.dictionaries),
    },
    { type: "FeatureStates", features: structuredClone(bundle.features) },
    {
      type: "KeyBindingsChanged",
      bindings: structuredClone(bundle.keyBindings),
    },
  ];
}

export interface SettingsMutators {
  emitAll: (events: CoreEvent[]) => void;
}

function termsEvent(bundle: SettingsBundle, id: string): CoreEvent {
  return {
    type: "DictionaryTerms",
    dictionaryId: id,
    terms: structuredClone(bundle.terms.get(id) ?? []),
    categories: [...(bundle.categories.get(id) ?? [])],
  };
}

const unknownDictionary: CommandResult = {
  status: "rejected",
  code: "UnknownItem",
  message: "辞書が見つかりません。",
};

/** カテゴリ・移動とコピー・CSV の取り込み（コアの規則の写し）。 */
function handleDictionaryExtras(
  command: Command,
  bundle: SettingsBundle,
  mutators: SettingsMutators,
): CommandResult | null {
  const has = (id: string) => bundle.dictionaries.some((d) => d.id === id);
  const changed = (id: string, extra: CoreEvent[] = []) => {
    bundle.dictionaries = syncTermCount(bundle.dictionaries, bundle.terms);
    mutators.emitAll([
      { type: "DictionariesChanged", dictionaries: structuredClone(bundle.dictionaries) },
      termsEvent(bundle, id),
      ...extra,
    ]);
    return { status: "accepted" } as const;
  };
  if (command.type === "SetDictionaryCategories") {
    if (!has(command.dictionaryId)) return unknownDictionary;
    const names = command.categories;
    if (names.some((c) => !c.trim() || c.trim() !== c) || new Set(names).size !== names.length) {
      return { status: "rejected", code: "InvalidSetting", message: "カテゴリが空か、同じカテゴリが 2 回あります。" };
    }
    bundle.categories.set(command.dictionaryId, [...names]);
    if (command.terms) bundle.terms.set(command.dictionaryId, structuredClone(command.terms));
    return changed(command.dictionaryId);
  }
  if (command.type === "TransferDictionaryTerms") {
    const { dictionaryId: from, targetDictionaryId: to } = command;
    if (!has(from) || !has(to)) return unknownDictionary;
    if (from === to) return { status: "rejected", code: "InvalidSetting", message: "同じ辞書へは移せません。" };
    const wanted = new Set(command.terms);
    const source = bundle.terms.get(from) ?? [];
    const picked = source.filter((t) => wanted.has(t.term));
    if (picked.length === 0) return { status: "rejected", code: "InvalidSetting", message: "移す語がありません。" };
    const merged = mergeTerms(bundle.terms.get(to) ?? [], structuredClone(picked));
    bundle.terms.set(to, merged.terms);
    if (command.mode === "move") bundle.terms.set(from, source.filter((t) => !wanted.has(t.term)));
    const target = bundle.dictionaries.find((d) => d.id === to)?.name ?? "ほかの辞書";
    return changed(from, [{
      type: "Notice",
      level: "info",
      code: "dictionaryTermsTransferred",
      message: `${picked.length} 語を「${target}」へ${command.mode === "move" ? "移しました" : "コピーしました"}（追加 ${merged.added}・同じ用語の置き換え ${merged.replaced}）。`,
    }]);
  }
  if (command.type === "ImportDictionaryCsv") {
    if (!has(command.dictionaryId)) return unknownDictionary;
    if (command.source.kind !== "text") {
      return { status: "rejected", code: "FeatureUnavailable", message: "プレビューではファイルのパスから読めません。" };
    }
    let incoming: DictionaryTerm[];
    try {
      incoming = parseCsvTerms(command.source.text);
    } catch (error) {
      return { status: "rejected", code: "InvalidSetting", message: (error as Error).message };
    }
    const merged = mergeTerms(command.replace ? [] : (bundle.terms.get(command.dictionaryId) ?? []), incoming);
    bundle.terms.set(command.dictionaryId, merged.terms);
    return changed(command.dictionaryId, [{
      type: "Notice",
      level: "info",
      code: "dictionaryCsvImported",
      message: command.replace
        ? `CSV の ${incoming.length} 語で辞書を置き換えました。`
        : `CSV から ${incoming.length} 語を取り込みました（追加 ${merged.added}・同じ用語の置き換え ${merged.replaced}）。`,
    }]);
  }
  return null;
}

function syncTermCount(
  dictionaries: DictionaryView[],
  terms: Map<string, DictionaryTerm[]>,
): DictionaryView[] {
  return dictionaries.map((d) => ({
    ...d,
    termCount: terms.get(d.id)?.length ?? 0,
  }));
}

export function handleSettingsCommand(
  command: Command,
  bundle: SettingsBundle,
  mutators: SettingsMutators,
): CommandResult | null {
  const extra = handleDictionaryExtras(command, bundle, mutators);
  if (extra) return extra;
  if (command.type === "SetKeyBindings") {
    const problem = keyBindingsProblem(command.bindings);
    if (problem) {
      return { status: "rejected", code: "InvalidSetting", message: problem };
    }
    bundle.keyBindings = structuredClone(command.bindings);
    mutators.emitAll([
      {
        type: "KeyBindingsChanged",
        bindings: structuredClone(bundle.keyBindings),
      },
    ]);
    return { status: "accepted" };
  }
  if (command.type === "SetRecognitionOptions") {
    const asr = { ...bundle.asr };
    if (command.primaryLanguage != null) {
      const language = asr.languages.find(
        (l) => l.code === command.primaryLanguage,
      );
      const reason = language
        ? language.unavailable
        : `「${command.primaryLanguage}」のモデルがありません。`;
      if (reason) {
        return {
          status: "rejected",
          code: "FeatureUnavailable",
          message: `主言語にできません: ${reason}`,
        };
      }
      asr.primaryLanguage = command.primaryLanguage;
    }
    if (command.mode != null) asr.recognitionMode = command.mode;
    bundle.asr = recomputeEffective(asr);
    mutators.emitAll([
      { type: "AsrSettingsChanged", settings: structuredClone(bundle.asr) },
    ]);
    return { status: "accepted" };
  }
  if (command.type === "SetChangeHistorySettings") {
    const name = command.editorName?.trim() ?? null;
    if (name !== null && (/[\r\n]/.test(name) || [...name].length > 100)) {
      return { status: "rejected", code: "InvalidSetting", message: "編集者名は改行なしで 100 文字までです。" };
    }
    setMockChangeHistory(name, command.recordChanges ?? null);
    bundle.asr = {
      ...bundle.asr,
      editorName: getMockConfiguredEditorName(),
      recordChanges: mockRecordChanges(),
    };
    mutators.emitAll([{ type: "AsrSettingsChanged", settings: structuredClone(bundle.asr) }]);
    return { status: "accepted" };
  }

  if (command.type === "SetAsrSettings") {
    let asr = { ...bundle.asr };
    if (command.english !== undefined && command.english !== null) {
      if (command.english && asr.englishUnavailable) {
        return {
          status: "rejected",
          code: "FeatureUnavailable",
          message: asr.englishUnavailable,
        };
      }
      asr.english = command.english;
    }
    if (command.normalize !== undefined && command.normalize !== null) {
      asr.normalize = command.normalize;
    }
    if (command.speakers !== undefined && command.speakers !== null) {
      asr.speakers = command.speakers;
    }
    if (command.suggestTerms !== undefined && command.suggestTerms !== null) {
      asr.suggestTerms = command.suggestTerms;
    }
    asr = recomputeEffective(asr);
    asr = { ...asr, engine: { kind: "waitingForIdle" } };
    bundle.asr = asr;
    mutators.emitAll([
      { type: "AsrSettingsChanged", settings: structuredClone(bundle.asr) },
    ]);
    bundle.asr = { ...bundle.asr, engine: { kind: "applied" } };
    mutators.emitAll([
      { type: "AsrSettingsChanged", settings: structuredClone(bundle.asr) },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "SetLivePartials") {
    bundle.asr = { ...bundle.asr, livePartials: command.enabled };
    mutators.emitAll([
      { type: "AsrSettingsChanged", settings: structuredClone(bundle.asr) },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "SetProjectRecognitionMode") {
    bundle.asr = recomputeEffective({
      ...bundle.asr,
      projectRecognitionMode: command.mode,
    });
    mutators.emitAll([
      { type: "AsrSettingsChanged", settings: structuredClone(bundle.asr) },
    ]);
    return { status: "accepted" };
  }
  if (command.type === "SetProjectAsrSetting") {
    let asr = { ...bundle.asr };
    if (command.setting === "english") asr.projectEnglish = command.value;
    if (command.setting === "normalize") asr.projectNormalize = command.value;
    if (command.setting === "speakers") asr.projectSpeakers = command.value;
    asr = recomputeEffective(asr);
    bundle.asr = asr;
    mutators.emitAll([
      { type: "AsrSettingsChanged", settings: structuredClone(bundle.asr) },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "SetProjectKnownSpeakers") {
    if (command.profileIds === null) {
      bundle.asr = { ...bundle.asr, knownSpeakers: null };
    } else {
      const profiles = bundle.voiceprints.profiles;
      bundle.asr = {
        ...bundle.asr,
        knownSpeakers: command.profileIds.map((id) => {
          const profile = profiles.find((p) => p.id === id);
          return {
            id,
            name: profile?.displayName ?? id,
            available: Boolean(profile),
          };
        }),
      };
    }
    mutators.emitAll([
      { type: "AsrSettingsChanged", settings: structuredClone(bundle.asr) },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "SetHotwords") {
    const rejected = command.terms.filter((t) => /[^\u0000-\uFFFF]/.test(t));
    const accepted = command.terms.filter((t) => !rejected.includes(t));
    bundle.asr = {
      ...bundle.asr,
      hotwords: accepted,
      rejectedHotwords: rejected,
      hotwordsApply: { kind: "applying" },
    };
    mutators.emitAll([
      { type: "AsrSettingsChanged", settings: structuredClone(bundle.asr) },
    ]);
    bundle.asr = { ...bundle.asr, hotwordsApply: { kind: "applied" } };
    mutators.emitAll([
      { type: "AsrSettingsChanged", settings: structuredClone(bundle.asr) },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "RefreshVoiceprints") {
    if (bundle.voiceprints.working) {
      return {
        status: "rejected",
        code: "VoiceprintBusy",
        message: "声紋ストアを更新中です。",
      };
    }
    bundle.voiceprints = { ...bundle.voiceprints, working: true };
    mutators.emitAll([
      {
        type: "VoiceprintsChanged",
        voiceprints: structuredClone(bundle.voiceprints),
      },
    ]);
    bundle.voiceprints = {
      ...bundle.voiceprints,
      working: false,
      state: { kind: "ready" },
    };
    mutators.emitAll([
      {
        type: "VoiceprintsChanged",
        voiceprints: structuredClone(bundle.voiceprints),
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "EnrollVoiceprint") {
    if (bundle.voiceprints.working) {
      return {
        status: "rejected",
        code: "VoiceprintBusy",
        message: "声紋ストアを更新中です。",
      };
    }
    if (command.to <= command.from) {
      return {
        status: "rejected",
        code: "InvariantViolation",
        message: "声紋登録の範囲が不正です。",
      };
    }
    const seconds = Math.max(
      1,
      Math.floor((command.to - command.from) / 16_000),
    );
    if (command.profileId) {
      const index = bundle.voiceprints.profiles.findIndex(
        (p) => p.id === command.profileId,
      );
      if (index < 0) {
        return {
          status: "rejected",
          code: "UnknownVoiceprint",
          message: "声紋プロフィールが見つかりません。",
        };
      }
      const current = bundle.voiceprints.profiles[index]!;
      const profiles = [...bundle.voiceprints.profiles];
      profiles[index] = {
        ...current,
        displayName: command.displayName || current.displayName,
        samples: current.samples + Math.max(1, Math.floor(seconds / 3)),
        seconds: current.seconds + seconds,
      };
      bundle.voiceprints = { ...bundle.voiceprints, profiles };
    } else {
      const id = `vp-${String(bundle.nextVpSerial).padStart(3, "0")}`;
      bundle.nextVpSerial += 1;
      bundle.voiceprints = {
        ...bundle.voiceprints,
        profiles: [
          ...bundle.voiceprints.profiles,
          {
            id,
            displayName: command.displayName || `話者${id}`,
            samples: Math.max(1, Math.floor(seconds / 3)),
            seconds,
            active: true,
          },
        ],
      };
    }
    mutators.emitAll([
      {
        type: "VoiceprintsChanged",
        voiceprints: structuredClone(bundle.voiceprints),
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "RenameVoiceprint") {
    const index = bundle.voiceprints.profiles.findIndex(
      (p) => p.id === command.profileId,
    );
    if (index < 0) {
      return {
        status: "rejected",
        code: "UnknownVoiceprint",
        message: "声紋プロフィールが見つかりません。",
      };
    }
    const profiles = [...bundle.voiceprints.profiles];
    profiles[index] = {
      ...profiles[index]!,
      displayName: command.displayName,
    };
    bundle.voiceprints = { ...bundle.voiceprints, profiles };
    mutators.emitAll([
      {
        type: "VoiceprintsChanged",
        voiceprints: structuredClone(bundle.voiceprints),
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "SetVoiceprintActive") {
    const index = bundle.voiceprints.profiles.findIndex(
      (p) => p.id === command.profileId,
    );
    if (index < 0) {
      return {
        status: "rejected",
        code: "UnknownVoiceprint",
        message: "声紋プロフィールが見つかりません。",
      };
    }
    const profiles = [...bundle.voiceprints.profiles];
    profiles[index] = { ...profiles[index]!, active: command.active };
    bundle.voiceprints = { ...bundle.voiceprints, profiles };
    mutators.emitAll([
      {
        type: "VoiceprintsChanged",
        voiceprints: structuredClone(bundle.voiceprints),
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "DeleteVoiceprint") {
    const exists = bundle.voiceprints.profiles.some(
      (p) => p.id === command.profileId,
    );
    if (!exists) {
      return {
        status: "rejected",
        code: "UnknownVoiceprint",
        message: "声紋プロフィールが見つかりません。",
      };
    }
    bundle.voiceprints = {
      ...bundle.voiceprints,
      profiles: bundle.voiceprints.profiles.filter(
        (p) => p.id !== command.profileId,
      ),
    };
    mutators.emitAll([
      {
        type: "VoiceprintsChanged",
        voiceprints: structuredClone(bundle.voiceprints),
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "BackupVoiceprints") {
    if (
      command.passphrase != null &&
      command.passphrase.length > 0 &&
      command.passphrase.length < 8
    ) {
      return {
        status: "rejected",
        code: "InvalidSetting",
        message: "パスフレーズは 8 文字以上にしてください。",
      };
    }
    const backup = {
      id: `vpb-${Date.now()}`,
      createdAt: new Date().toISOString(),
      kind: (command.passphrase ? "passphrase" : "device") as
        | "passphrase"
        | "device",
      profiles: bundle.voiceprints.profiles.length,
    };
    bundle.voiceprints = {
      ...bundle.voiceprints,
      backups: [backup, ...bundle.voiceprints.backups],
    };
    mutators.emitAll([
      {
        type: "VoiceprintsChanged",
        voiceprints: structuredClone(bundle.voiceprints),
      },
      {
        type: "Notice",
        level: "info",
        code: "voiceprintBackupCreated",
        message: "声紋ストアをバックアップしました。",
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "RestoreVoiceprints") {
    const backup = command.backupId
      ? bundle.voiceprints.backups.find((b) => b.id === command.backupId)
      : bundle.voiceprints.backups[0];
    if (!backup && !command.path) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "声紋バックアップが見つかりません。",
      };
    }
    mutators.emitAll([
      {
        type: "Notice",
        level: "info",
        code: "voiceprintRestored",
        message: "声紋ストアを復元しました。",
      },
      {
        type: "VoiceprintsChanged",
        voiceprints: structuredClone(bundle.voiceprints),
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "CreateDictionary") {
    const id = `dict-${String(bundle.nextDictSerial).padStart(3, "0")}`;
    bundle.nextDictSerial += 1;
    bundle.dictionaries = [
      ...bundle.dictionaries,
      { id, name: command.name, common: false, termCount: 0 },
    ];
    bundle.terms.set(id, []);
    mutators.emitAll([
      {
        type: "DictionariesChanged",
        dictionaries: structuredClone(bundle.dictionaries),
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "RenameDictionary") {
    const index = bundle.dictionaries.findIndex(
      (d) => d.id === command.dictionaryId,
    );
    if (index < 0) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "辞書が見つかりません。",
      };
    }
    if (bundle.dictionaries[index]!.common) {
      return {
        status: "rejected",
        code: "InvariantViolation",
        message: "共通辞書は名前を変更できません。",
      };
    }
    const dictionaries = [...bundle.dictionaries];
    dictionaries[index] = {
      ...dictionaries[index]!,
      name: command.name,
    };
    bundle.dictionaries = dictionaries;
    mutators.emitAll([
      {
        type: "DictionariesChanged",
        dictionaries: structuredClone(bundle.dictionaries),
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "DeleteDictionary") {
    const target = bundle.dictionaries.find(
      (d) => d.id === command.dictionaryId,
    );
    if (!target) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "辞書が見つかりません。",
      };
    }
    if (target.common) {
      return {
        status: "rejected",
        code: "InvariantViolation",
        message: "共通辞書は削除できません。",
      };
    }
    bundle.dictionaries = bundle.dictionaries.filter(
      (d) => d.id !== command.dictionaryId,
    );
    bundle.terms.delete(command.dictionaryId);
    bundle.categories.delete(command.dictionaryId);
    bundle.asr = {
      ...bundle.asr,
      projectDictionaries: bundle.asr.projectDictionaries.filter(
        (d) => d.id !== command.dictionaryId,
      ),
    };
    mutators.emitAll([
      {
        type: "DictionariesChanged",
        dictionaries: structuredClone(bundle.dictionaries),
      },
      { type: "AsrSettingsChanged", settings: structuredClone(bundle.asr) },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "SetDictionaryTerms") {
    if (!bundle.dictionaries.some((d) => d.id === command.dictionaryId)) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "辞書が見つかりません。",
      };
    }
    bundle.terms.set(command.dictionaryId, structuredClone(command.terms));
    bundle.dictionaries = syncTermCount(bundle.dictionaries, bundle.terms);
    mutators.emitAll([
      {
        type: "DictionariesChanged",
        dictionaries: structuredClone(bundle.dictionaries),
      },
      termsEvent(bundle, command.dictionaryId),
    ]);
    return { status: "accepted" };
  }

  if (command.type === "AddDictionaryTerm") {
    if (!bundle.dictionaries.some((d) => d.id === command.dictionaryId)) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "辞書が見つかりません。",
      };
    }
    const current = bundle.terms.get(command.dictionaryId) ?? [];
    const { term, alias } = command;
    // 同じ用語があれば、誤りだけを加える（コアと同じ）。
    const next: DictionaryTerm[] = current.some((t) => t.term === term)
      ? current.map((t) =>
          t.term === term && alias && !t.aliases.includes(alias)
            ? { ...t, aliases: [...t.aliases, alias] }
            : t,
        )
      : [
          ...current,
          { term, reading: null, aliases: alias ? [alias] : [], boost: null, category: null },
        ];
    bundle.terms.set(command.dictionaryId, next);
    bundle.dictionaries = syncTermCount(bundle.dictionaries, bundle.terms);
    mutators.emitAll([
      {
        type: "DictionariesChanged",
        dictionaries: structuredClone(bundle.dictionaries),
      },
      termsEvent(bundle, command.dictionaryId),
    ]);
    return { status: "accepted" };
  }

  if (
    command.type === "UpdateDictionaryTerm" ||
    command.type === "DeleteDictionaryTerm"
  ) {
    if (!bundle.dictionaries.some((d) => d.id === command.dictionaryId)) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "辞書が見つかりません。",
      };
    }
    const current = bundle.terms.get(command.dictionaryId) ?? [];
    const target =
      command.type === "UpdateDictionaryTerm" ? command.original : command.term;
    if (target != null && !current.some((t) => t.term === target)) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: `用語「${target}」が見つかりません。`,
      };
    }
    let next: DictionaryTerm[];
    if (command.type === "DeleteDictionaryTerm") {
      next = current.filter((t) => t.term !== command.term);
    } else {
      const term = {
        ...command.term,
        term: command.term.term.trim(),
        reading: command.term.reading || null,
        category: command.term.category || null,
      };
      if (!term.term) {
        return {
          status: "rejected",
          code: "InvalidSetting",
          message: "用語が空です。",
        };
      }
      next =
        command.original == null
          ? [...current, term]
          : current.map((t) => (t.term === command.original ? term : t));
      if (new Set(next.map((t) => t.term)).size !== next.length) {
        return {
          status: "rejected",
          code: "InvalidSetting",
          message: `同じ用語が 2 回あります: 「${term.term}」`,
        };
      }
    }
    bundle.terms.set(command.dictionaryId, next);
    bundle.dictionaries = syncTermCount(bundle.dictionaries, bundle.terms);
    mutators.emitAll([
      {
        type: "DictionariesChanged",
        dictionaries: structuredClone(bundle.dictionaries),
      },
      termsEvent(bundle, command.dictionaryId),
    ]);
    return { status: "accepted" };
  }

  if (command.type === "RequestDictionaryTerms") {
    if (!bundle.dictionaries.some((d) => d.id === command.dictionaryId)) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "辞書が見つかりません。",
      };
    }
    mutators.emitAll([
      termsEvent(bundle, command.dictionaryId),
    ]);
    return { status: "accepted" };
  }

  if (command.type === "SetProjectDictionaries") {
    bundle.asr = {
      ...bundle.asr,
      projectDictionaries: command.dictionaryIds.map((id) => {
        const dict = bundle.dictionaries.find((d) => d.id === id);
        return {
          id,
          name: dict?.name ?? id,
          available: Boolean(dict),
        };
      }),
      // 辞書を変えたらモデルを読み込み直す（少し経って反映済みになる）。
      engine: { kind: "applying" },
    };
    mutators.emitAll([
      { type: "AsrSettingsChanged", settings: structuredClone(bundle.asr) },
    ]);
    setTimeout(() => {
      bundle.asr = { ...bundle.asr, engine: { kind: "applied" } };
      mutators.emitAll([
        { type: "AsrSettingsChanged", settings: structuredClone(bundle.asr) },
      ]);
    }, 900);
    return { status: "accepted" };
  }

  if (command.type === "ExportAudio") {
    // Mock: 1 秒の無音の WAV を偽のファイルシステムへ置く（本物はコアが原本を写す）。
    const rate = 16_000;
    const bytes = new Uint8Array(44 + rate * 2);
    const view = new DataView(bytes.buffer);
    const text = (at: number, value: string) =>
      [...value].forEach((c, i) => view.setUint8(at + i, c.charCodeAt(0)));
    text(0, "RIFF");
    view.setUint32(4, 36 + rate * 2, true);
    text(8, "WAVEfmt ");
    view.setUint32(16, 16, true);
    view.setUint16(20, 1, true);
    view.setUint16(22, 1, true);
    view.setUint32(24, rate, true);
    view.setUint32(28, rate * 2, true);
    view.setUint16(32, 2, true);
    view.setUint16(34, 16, true);
    text(36, "data");
    view.setUint32(40, rate * 2, true);
    mockWriteFile(command.path, bytes);
    setTimeout(() => {
      mutators.emitAll([
        {
          type: "Notice",
          level: "info",
          code: "audioExported",
          message: `音声をエクスポートしました: ${command.path}`,
        },
      ]);
    }, 300);
    return { status: "accepted" };
  }

  if (command.type === "ExportSettings") {
    mutators.emitAll([
      {
        type: "Notice",
        level: "info",
        code: "settingsExported",
        message: `設定をエクスポートしました: ${command.path}`,
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "ExportKeyBindings") {
    mutators.emitAll([
      {
        type: "Notice",
        level: "info",
        code: "keyBindingsExported",
        message: `キーの割り当てをエクスポートしました: ${command.path}`,
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "ImportKeyBindings") {
    // ファイルは読めないので、決まった中身を取り込んだことにする。
    bundle.keyBindings = [{ action: "saveAs", keys: ["Ctrl+Shift+S"] }];
    mutators.emitAll([
      { type: "KeyBindingsChanged", bindings: structuredClone(bundle.keyBindings) },
      {
        type: "Notice",
        level: "info",
        code: "keyBindingsImported",
        message: `キーの割り当てを取り込みました: ${command.path}`,
      },
    ]);
    return { status: "accepted" };
  }

  if (command.type === "ImportSettings") {
    mutators.emitAll([
      {
        type: "Notice",
        level: "info",
        code: "settingsImported",
        message: `設定を取り込みました: ${command.path}`,
      },
      { type: "DisplaySettingsImported", display: '{"lineHeight":2,"ui":{"bodySize":20}}' },
      { type: "AsrSettingsChanged", settings: structuredClone(bundle.asr) },
      { type: "FeatureStates", features: structuredClone(bundle.features) },
    ]);
    return { status: "accepted" };
  }

  return null;
}

/** コアの `key_bindings::check` と同じ規則（操作の重複・キーの競合）。 */
function keyBindingsProblem(bindings: KeyBinding[]): string | null {
  if (bindings.length > 256) return "割り当ては 256 個までです。";
  const actions = new Set<string>();
  for (const b of bindings) {
    const keys = new Set<string>();
    if (!b.action || [...b.action].length > 64)
      return "操作の名前が正しくありません。";
    if (actions.has(b.action)) return `操作「${b.action}」が二度あります。`;
    actions.add(b.action);
    if (b.keys.length > 4) return "1 つの操作のキーは 4 個までです。";
    for (const key of b.keys) {
      const normalized = key.trim().toLowerCase();
      if (!normalized || [...key].length > 64)
        return "キーの表記が正しくありません。";
      if (keys.has(normalized)) return `「${key}」が「${b.action}」に二度あります。`;
      keys.add(normalized);
    }
  }
  return null;
}
