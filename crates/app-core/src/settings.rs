//! ASR 設定と辞書（P7, 基本仕様 16.20.3・16.20.4・16.37.1・16.37.5）。
//!
//! - アプリ共通の設定（英語認識・正文化・ホットワード）と辞書は、アプリ管理 DB（`store`）に
//!   自動で保存する。DB を開けなければ作り直さず、メモリ上で動かして保存できないことを知らせる。
//! - 英語認識・正文化・辞書はエンジンの生成時の設定なので、変わったらアクターがエンジンを
//!   作り直す（録音・認識の終わった後。実行中の処理の条件は変えない）。
//! - ホットワードは実行中のエンジンへそのまま反映できる（次の確定から効く, ライブラリの
//!   `asr_engine_set_hotwords`）。
//! - プロジェクトごとの上書き・追加辞書・既知話者は .vdoc に保存する（ADR-0005 §5・§6）。

use messages::tr;
use std::path::Path;

use contract::{
    AsrSettingsView, Command, CommandResult, CoreEvent, CsvSource, DictionaryTerm, DictionaryView,
    LanguageOption, NoticeLevel, ProjectAsrSetting, ProjectDictionaryView, RecognitionMode,
    RejectCode, SettingsApply, TermTransferMode,
};
use store::{COMMON_DICTIONARY, DictionaryInfo, Store, StoreError, Term};

use crate::core::Core;

/// ホットワードの数の上限。
pub const MAX_HOTWORDS: usize = 200;

pub(crate) const ENGLISH: &str = "asr.english";
pub(crate) const NORMALIZE: &str = "asr.normalize";
pub(crate) const SPEAKERS: &str = "asr.speakers";
pub(crate) const SUGGEST_TERMS: &str = "asr.suggestTerms";
pub(crate) const LIVE_PARTIALS: &str = "asr.livePartials";
pub(crate) const HOTWORDS: &str = "asr.hotwords";
pub(crate) const RECOGNITION_MODE: &str = "asr.recognitionMode";
pub(crate) const PRIMARY_LANGUAGE: &str = "asr.primaryLanguage";
pub(crate) const EDITOR_NAME: &str = "history.editorName";
pub(crate) const RECORD_CHANGES: &str = "history.recordChanges";
/// 編集者名の最大の長さ（文字）。
pub(crate) const MAX_EDITOR_NAME_CHARS: usize = 100;
/// 主モデルの言語（同梱するモデルは日本語）。
pub const MAIN_LANGUAGE: &str = "ja";
/// プロジェクトのバックアップの周期（分）。
pub(crate) const BACKUP_MINUTES: &str = "backup.intervalMinutes";
/// 自動保存の間隔（分）。0 はしない。
pub(crate) const AUTOSAVE_MINUTES: &str = "save.autosaveMinutes";

/// エンジンの生成時の設定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineConfig {
    /// 英語モデルを読み込む。
    pub english: bool,
    /// 正文化。
    pub normalize: bool,
    /// 話者識別（話者分離。声紋が使えれば登録した人の識別も）。
    pub speakers: bool,
    /// 用語辞書のファイル（ライブラリの JSON 形式）。無ければ辞書なし。
    pub dictionary: Option<std::path::PathBuf>,
    /// 認識モード（ライブラリの `input_mode`）。
    pub mode: RecognitionMode,
    /// 主言語（ライブラリの `language`。言語識別が不確実なときの言語）。
    pub language: String,
}

impl EngineConfig {
    /// 既定（英語なし・正文化・話者識別あり・辞書なし・auto・日本語）。
    pub fn new(english: bool, normalize: bool, speakers: bool) -> Self {
        Self {
            english,
            normalize,
            speakers,
            dictionary: None,
            mode: RecognitionMode::Auto,
            language: MAIN_LANGUAGE.into(),
        }
    }
}

#[derive(Debug)]
#[allow(clippy::struct_excessive_bools)] // 設定の値と「知らせていない変化」の印
pub(crate) struct Settings {
    pub(crate) store: Option<Store>,
    storage_problem: Option<String>,
    pub(crate) english: bool,
    pub(crate) normalize: bool,
    pub(crate) speakers: bool,
    pub(crate) suggest_terms: bool,
    /// 認識経過表示（話している途中の文字を計算して出す）。
    pub(crate) live_partials: bool,
    /// 変更履歴に残す編集者名（無ければ OS のログイン名）。
    pub(crate) editor_name: Option<String>,
    /// 発話単位の変更履歴を残すか。
    pub(crate) record_changes: bool,
    pub(crate) hotwords: Vec<String>,
    pub(crate) recognition_mode: RecognitionMode,
    pub(crate) primary_language: String,
    /// キー割り当ての変更（既定から変えた操作だけ, UX-11）。
    pub(crate) key_bindings: Vec<contract::KeyBinding>,
    pub(crate) key_bindings_changed: bool,
    /// 機能の状態（エンジンの作り手から, UX-14）。
    pub(crate) features: Vec<contract::FeatureEntry>,
    /// メモリ不足で止めている機能（16.37.4）。
    pub(crate) limited_by_memory: Vec<contract::FeatureKey>,
    /// 直近の認識でライブラリが選んだ入力の扱い（A3）。
    pub(crate) input_mode_used: Option<String>,
    /// Web会議（マイクと PC の音の両方）を録れる環境か（保存しない）。
    pub(crate) meeting_supported: bool,
    /// 録音に使う入力デバイスの ID（無しは標準の音源, UX-06）。
    pub(crate) input_device: Option<String>,
    /// 録音に使う入力チャンネル（無しはすべて, UX-06）。
    pub(crate) input_channels: Option<Vec<u16>>,
    /// 入力レベルの確認中（保存しない）。
    pub(crate) input_level_test: bool,
    rejected: Vec<String>,
    pub(crate) english_unavailable: Option<String>,
    engine_apply: SettingsApply,
    hotwords_apply: SettingsApply,
    dictionaries: Vec<DictionaryInfo>,
    /// 辞書の中身が変わるたびに増える（エンジン用の辞書を作り直す）。
    dictionary_version: u64,
    /// ホットワードが変わるたびに増える（古い反映の結果を捨てる）。
    pub(crate) hotwords_version: u64,
    pub(crate) changed: bool,
    /// 前のアプリ管理 DB のバックアップから、DB に書いた（終了時のバックアップの要否）。
    pub(crate) db_written: bool,
    dictionaries_changed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let mut settings = Self {
            store: None,
            storage_problem: Some(tr!("appSettings.default").into()),
            english: false,
            normalize: true,
            speakers: true,
            suggest_terms: true,
            live_partials: false,
            editor_name: None,
            record_changes: true,
            hotwords: Vec::new(),
            recognition_mode: RecognitionMode::Auto,
            primary_language: MAIN_LANGUAGE.into(),
            key_bindings: Vec::new(),
            key_bindings_changed: false,
            features: Vec::new(),
            limited_by_memory: Vec::new(),
            input_mode_used: None,
            meeting_supported: false,
            input_device: None,
            input_channels: None,
            input_level_test: false,
            rejected: Vec::new(),
            english_unavailable: Some(tr!("appSettings.default2").into()),
            engine_apply: SettingsApply::Applied,
            hotwords_apply: SettingsApply::Applied,
            dictionaries: Vec::new(),
            dictionary_version: 0,
            hotwords_version: 0,
            changed: false,
            db_written: false,
            dictionaries_changed: false,
        };
        // 保存先が決まるまではメモリ上の DB で動かす。
        match Store::open_in_memory() {
            Ok(store) => settings.use_store(store),
            Err(e) => settings.storage_problem = Some(e.to_string()),
        }
        settings
    }
}

impl Settings {
    /// 変更履歴に残す編集者名（設定の名前、無ければ OS のログイン名）。
    pub(crate) fn editor(&self) -> String {
        self.editor_name
            .clone()
            .unwrap_or_else(crate::lock::user_name)
    }

    fn use_store(&mut self, store: Store) {
        self.english = store.setting(ENGLISH).ok().flatten().unwrap_or(false);
        self.normalize = store.setting(NORMALIZE).ok().flatten().unwrap_or(true);
        self.speakers = store.setting(SPEAKERS).ok().flatten().unwrap_or(true);
        self.suggest_terms = store.setting(SUGGEST_TERMS).ok().flatten().unwrap_or(true);
        self.live_partials = store.setting(LIVE_PARTIALS).ok().flatten().unwrap_or(false);
        self.editor_name = store
            .setting::<String>(EDITOR_NAME)
            .ok()
            .flatten()
            .filter(|n| !n.trim().is_empty());
        self.record_changes = store.setting(RECORD_CHANGES).ok().flatten().unwrap_or(true);
        self.hotwords = store
            .setting::<Vec<String>>(HOTWORDS)
            .ok()
            .flatten()
            .filter(|terms| check_hotwords(terms).is_ok())
            .unwrap_or_default();
        self.recognition_mode = store
            .setting(RECOGNITION_MODE)
            .ok()
            .flatten()
            .unwrap_or_default();
        self.primary_language = store
            .setting::<String>(PRIMARY_LANGUAGE)
            .ok()
            .flatten()
            .filter(|code| language_unavailable(code).is_none())
            .unwrap_or_else(|| MAIN_LANGUAGE.into());
        self.key_bindings = store
            .setting::<Vec<contract::KeyBinding>>(crate::key_bindings::KEY_BINDINGS)
            .ok()
            .flatten()
            .filter(|b| crate::key_bindings::check(b).is_ok())
            .unwrap_or_default();
        self.key_bindings_changed = true;
        self.input_device = store
            .setting::<String>(crate::input_device::INPUT_DEVICE)
            .ok()
            .flatten()
            .filter(|id| !id.is_empty());
        self.input_channels = store
            .setting::<Vec<u16>>(crate::input_device::INPUT_CHANNELS)
            .ok()
            .flatten()
            .filter(|c| !c.is_empty());
        self.dictionaries = store.dictionaries().unwrap_or_default();
        self.store = Some(store);
        self.dictionary_version += 1;
        self.hotwords_version += 1;
        self.changed = true;
        self.dictionaries_changed = true;
    }

    /// 書き込みの失敗は変更を保ったまま知らせる（アプリを閉じると失われる）。
    pub(crate) fn persist<T: serde::Serialize>(&mut self, key: &str, value: &T) -> Vec<CoreEvent> {
        let Some(store) = &self.store else {
            return Vec::new();
        };
        match store.set_setting(key, value) {
            Ok(()) => {
                self.db_written = true;
                Vec::new()
            }
            Err(e) => {
                let message = tr!("appSettings.persist", e = e);
                self.storage_problem = Some(message.clone());
                vec![notice(NoticeLevel::Warning, "settingsNotSaved", message)]
            }
        }
    }
}

/// 主言語の候補（コードと表示名）。
fn languages() -> [(&'static str, &'static str); 2] {
    [
        (MAIN_LANGUAGE, tr!("appSettings.languages")),
        ("en", tr!("appSettings.languages2")),
    ]
}

/// 主言語にできない理由。主モデルは日本語だけなので、ほかの言語は追加モデル（英語認識）として
/// 使い、主言語にはできない。
pub(crate) fn language_unavailable(code: &str) -> Option<String> {
    match code {
        MAIN_LANGUAGE => None,
        "en" => Some(tr!("appSettings.languageUnavailable").into()),
        _ => Some(tr!("appSettings.languageUnavailable2", code = code)),
    }
}

/// 選んだモードの補足。separate はチャンネルごとに認識するが、1 チャンネルの音声には分けるものが無い。
fn mode_note(mode: RecognitionMode) -> Option<String> {
    match mode {
        RecognitionMode::Mix | RecognitionMode::Auto => None,
        RecognitionMode::Separate => Some(tr!("appSettings.modeNote").into()),
    }
}

fn notice(level: NoticeLevel, code: &str, message: String) -> CoreEvent {
    CoreEvent::Notice {
        level,
        code: code.into(),
        message,
    }
}

fn rejected(code: RejectCode, message: impl Into<String>) -> (CommandResult, Vec<CoreEvent>) {
    (CommandResult::rejected(code, message), Vec::new())
}

fn store_rejection(error: &StoreError) -> (CommandResult, Vec<CoreEvent>) {
    let code = match error {
        StoreError::Invalid(_) => RejectCode::InvalidSetting,
        StoreError::NotFound => RejectCode::UnknownItem,
        _ => RejectCode::FeatureUnavailable,
    };
    rejected(code, error.to_string())
}

/// ホットワードの規則（ライブラリは `語:重み` を重みとして読むので `:` とタブは使えない）。
pub fn check_hotwords(terms: &[String]) -> Result<(), String> {
    if terms.len() > MAX_HOTWORDS {
        return Err(tr!(
            "appSettings.checkHotwords",
            max_hotwords = MAX_HOTWORDS
        ));
    }
    let mut seen = std::collections::HashSet::new();
    for term in terms {
        if term.trim().is_empty() || term.trim() != term {
            return Err(tr!("appSettings.checkHotwords2", term = term));
        }
        if term.chars().count() > store::MAX_TEXT_CHARS {
            return Err(tr!(
                "appSettings.checkHotwords3",
                max_text_chars = store::MAX_TEXT_CHARS,
                term = term
            ));
        }
        if term.chars().any(|c| c.is_control() || c == ':') {
            return Err(tr!("appSettings.checkHotwords4", term = term));
        }
        if !seen.insert(term.as_str()) {
            return Err(tr!("appSettings.checkHotwords5", term = term));
        }
    }
    Ok(())
}

fn to_view(term: Term) -> DictionaryTerm {
    DictionaryTerm {
        term: term.term,
        reading: term.reading,
        aliases: term.aliases,
        boost: term.boost,
        category: term.category,
    }
}

fn from_view(term: DictionaryTerm) -> Term {
    Term {
        term: term.term,
        reading: term.reading.filter(|r| !r.is_empty()),
        aliases: term.aliases,
        boost: term.boost,
        category: term.category.filter(|c| !c.is_empty()),
    }
}

impl Core {
    /// アプリ管理 DB を開く（無ければ作る）。開けなければ作り直さず、メモリ上の設定のまま動く。
    pub(crate) fn attach_settings(&mut self, path: &Path) -> Vec<CoreEvent> {
        match Store::open(path) {
            Ok(store) => {
                let minutes = store
                    .setting::<u32>(BACKUP_MINUTES)
                    .ok()
                    .flatten()
                    .filter(|m| crate::backup::valid_backup_minutes(*m));
                let autosave = store
                    .setting::<u32>(AUTOSAVE_MINUTES)
                    .ok()
                    .flatten()
                    .filter(|m| crate::backup::valid_autosave_minutes(*m));
                self.settings.use_store(store);
                self.settings.storage_problem = None;
                let mut events = match minutes {
                    Some(minutes) => self.set_backup_interval(minutes).1,
                    None => Vec::new(),
                };
                if autosave.is_some() {
                    events.extend(self.set_autosave_interval(autosave).1);
                }
                events
            }
            Err(e) => self.attach_settings_failed(&tr!(
                "appSettings.attachSettings",
                e = e,
                path = path.display()
            )),
        }
    }

    /// アプリ管理 DB のファイルを使っている（メモリ上の代わりではない）。
    pub(crate) fn settings_attached(&self) -> bool {
        self.settings.store.is_some() && self.settings.storage_problem.is_none()
    }

    /// アプリ管理 DB を閉じる（復元で置き換える前）。設定はメモリ上の値のまま。
    pub(crate) fn release_settings_store(&mut self) -> Option<store::StoreSummary> {
        let summary = self.settings.store.as_ref().and_then(|s| s.summary().ok());
        self.settings.store = None;
        summary
    }

    /// アプリ管理 DB を使えない: メモリ上の設定のまま動き、保存できないことを知らせる。
    pub(crate) fn attach_settings_failed(&mut self, reason: &str) -> Vec<CoreEvent> {
        let message = tr!("appSettings.attachSettingsFailed", reason = reason);
        self.settings.storage_problem = Some(message.clone());
        self.settings.changed = true;
        vec![notice(NoticeLevel::Error, "settingsUnavailable", message)]
    }

    /// 設定を 1 つ保存する（失敗は変更を保ったまま知らせる）。
    pub(crate) fn persist_setting<T: serde::Serialize>(
        &mut self,
        key: &str,
        value: &T,
    ) -> Vec<CoreEvent> {
        self.settings.persist(key, value)
    }

    /// 英語認識を使えるか（エンジンを作れる部品が決める）。
    pub(crate) fn set_english_unavailable(&mut self, reason: Option<String>) {
        if self.settings.english_unavailable != reason {
            self.settings.english_unavailable = reason;
            self.settings.changed = true;
        }
    }

    /// 声紋の人の一覧（既知話者の選択と表示）。
    pub(crate) fn voiceprint_profiles(&self) -> Vec<contract::VoiceprintProfileView> {
        match self.voiceprint_event() {
            CoreEvent::VoiceprintsChanged { voiceprints } => voiceprints.profiles,
            _ => Vec::new(),
        }
    }

    /// 設定の表示が変わった（次に知らせる）。
    pub(crate) fn settings_changed(&mut self) {
        self.settings.changed = true;
    }

    /// プロジェクトが替わった・その設定が変わった（エンジンの設定と表示を作り直す）。
    pub(crate) fn project_settings_changed(&mut self) {
        self.settings.dictionary_version += 1;
        self.settings.changed = true;
    }

    /// この文書で話者を識別するか。
    pub(crate) fn recognizes_speakers(&self) -> bool {
        self.effective().2
    }

    /// 実際に使う英語認識・正文化・話者識別（プロジェクトの上書き、無ければアプリ共通の値）。
    fn effective(&self) -> (bool, bool, bool) {
        let project = &self.project.settings;
        (
            project.english.unwrap_or(self.settings.english),
            project.normalize.unwrap_or(self.settings.normalize),
            project.speakers.unwrap_or(self.settings.speakers),
        )
    }

    fn known_speakers(&self) -> Option<Vec<ProjectDictionaryView>> {
        let profiles = self.voiceprint_profiles();
        self.project.settings.known_speakers.as_ref().map(|known| {
            known
                .iter()
                .map(|r| {
                    let here = profiles.iter().find(|p| p.id == r.id);
                    ProjectDictionaryView {
                        id: r.id.clone(),
                        name: here.map_or_else(|| r.name.clone(), |p| p.display_name.clone()),
                        available: here.is_some(),
                    }
                })
                .collect()
        })
    }

    /// 既知話者を限定しているとき、限定外の人と識別された話者ラベルを外す（強制割当しない）。
    pub(crate) fn allowed_speaker<'a>(
        &self,
        label: Option<&'a str>,
        status: Option<&str>,
    ) -> Option<&'a str> {
        let label = label?;
        match &self.project.settings.known_speakers {
            Some(known) if status == Some("identified") && !known.iter().any(|r| r.id == label) => {
                None
            }
            _ => Some(label),
        }
    }

    fn project_dictionaries(&self) -> Vec<ProjectDictionaryView> {
        self.project
            .settings
            .dictionaries
            .iter()
            .map(|r| {
                let here = self.settings.dictionaries.iter().find(|d| d.id == r.id);
                ProjectDictionaryView {
                    id: r.id.clone(),
                    name: here.map_or_else(|| r.name.clone(), |d| d.name.clone()),
                    available: here.is_some(),
                }
            })
            .collect()
    }

    pub(crate) fn asr_settings_event(&self) -> CoreEvent {
        let s = &self.settings;
        let (effective_english, effective_normalize, effective_speakers) = self.effective();
        CoreEvent::AsrSettingsChanged {
            settings: AsrSettingsView {
                english: s.english,
                english_unavailable: s.english_unavailable.clone(),
                normalize: s.normalize,
                project_english: self.project.settings.english,
                project_normalize: self.project.settings.normalize,
                effective_english,
                effective_normalize,
                project_dictionaries: self.project_dictionaries(),
                speakers: s.speakers,
                project_speakers: self.project.settings.speakers,
                effective_speakers,
                known_speakers: self.known_speakers(),
                suggest_terms: s.suggest_terms,
                live_partials: s.live_partials,
                recognition_mode: s.recognition_mode,
                recognition_mode_note: mode_note(self.effective_recognition_mode()),
                project_recognition_mode: self.project_recognition_mode(),
                effective_recognition_mode: self.effective_recognition_mode(),
                input_mode_used: s.input_mode_used.clone(),
                primary_language: s.primary_language.clone(),
                languages: languages()
                    .iter()
                    .map(|(code, label)| LanguageOption {
                        code: (*code).into(),
                        label: (*label).into(),
                        unavailable: language_unavailable(code),
                    })
                    .collect(),
                hotwords: s.hotwords.clone(),
                rejected_hotwords: s.rejected.clone(),
                engine: s.engine_apply.clone(),
                hotwords_apply: s.hotwords_apply.clone(),
                storage_problem: s.storage_problem.clone(),
                editor_name: s.editor_name.clone().unwrap_or_default(),
                default_editor_name: crate::lock::user_name(),
                record_changes: s.record_changes,
            },
        }
    }

    pub(crate) fn dictionaries_event(&self) -> CoreEvent {
        CoreEvent::DictionariesChanged {
            dictionaries: self
                .settings
                .dictionaries
                .iter()
                .map(|d| DictionaryView {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    common: d.common,
                    term_count: u32::try_from(d.term_count).unwrap_or(u32::MAX),
                })
                .collect(),
        }
    }

    /// 知らせていない設定・辞書の変化。
    pub fn take_settings_changes(&mut self) -> Vec<CoreEvent> {
        let mut events = Vec::new();
        if std::mem::take(&mut self.settings.changed) {
            events.push(self.asr_settings_event());
        }
        if std::mem::take(&mut self.settings.dictionaries_changed) {
            events.push(self.dictionaries_event());
        }
        if std::mem::take(&mut self.settings.key_bindings_changed) {
            events.push(self.key_bindings_event());
        }
        events
    }

    /// 求めるエンジンの設定（辞書は呼び出し側が作る）。ライブ・ファイル認識で共通。
    pub fn wanted_engine_config(&self, dictionary: Option<std::path::PathBuf>) -> EngineConfig {
        let (english, normalize, speakers) = self.wanted_engine();
        EngineConfig {
            dictionary,
            mode: self.effective_recognition_mode(),
            language: self.settings.primary_language.clone(),
            ..EngineConfig::new(english, normalize, speakers)
        }
    }

    /// エンジンに求める英語認識・正文化・話者識別。英語モデルが使えなければ英語なし。
    pub fn wanted_engine(&self) -> (bool, bool, bool) {
        let (english, normalize, speakers) = self.effective();
        let limited = &self.settings.limited_by_memory;
        (
            english
                && self.settings.english_unavailable.is_none()
                && !limited.contains(&contract::FeatureKey::EnglishModel),
            normalize,
            speakers && !limited.contains(&contract::FeatureKey::Diarization),
        )
    }

    pub fn dictionary_version(&self) -> u64 {
        self.settings.dictionary_version
    }

    /// エンジン用の辞書（ライブラリの JSON 形式）。共通辞書、プロジェクトで選んだ追加辞書の順に
    /// 優先する（この PC に無い辞書は使わない）。語が無ければ `None`。
    pub fn engine_dictionary(&self) -> Option<String> {
        let store = self.settings.store.as_ref()?;
        let mut all = vec![store.terms(COMMON_DICTIONARY).ok()?];
        for r in &self.project.settings.dictionaries {
            if let Ok(terms) = store.terms(&r.id) {
                all.push(terms);
            }
        }
        store::engine_dictionary_json(&all)
    }

    pub fn hotwords(&self) -> (u64, Vec<String>) {
        (
            self.settings.hotwords_version,
            self.settings.hotwords.clone(),
        )
    }

    pub(crate) fn set_engine_apply(&mut self, state: SettingsApply) {
        if self.settings.engine_apply != state {
            self.settings.engine_apply = state;
            self.settings.changed = true;
        }
    }

    pub(crate) fn set_hotwords_apply(&mut self, state: SettingsApply) {
        if self.settings.hotwords_apply != state {
            self.settings.hotwords_apply = state;
            self.settings.changed = true;
        }
    }

    /// ホットワードの反映の結果（古い版の結果は捨てる）。
    pub(crate) fn hotwords_applied(&mut self, version: u64, result: Result<Vec<String>, String>) {
        if version != self.settings.hotwords_version {
            return;
        }
        match result {
            Ok(rejected) => {
                self.settings.rejected = rejected;
                self.set_hotwords_apply(SettingsApply::Applied);
            }
            Err(reason) => {
                self.settings.rejected.clear();
                self.set_hotwords_apply(SettingsApply::Failed { reason });
            }
        }
        self.settings.changed = true;
    }

    /// 設定・辞書のコマンド。変わった状態は [`Core::take_settings_changes`] で取り出す
    /// （アクターはエンジンへの適用の状態を決めてから知らせる）。
    pub(crate) fn execute_settings(&mut self, command: Command) -> (CommandResult, Vec<CoreEvent>) {
        match command {
            Command::SetAsrSettings {
                english,
                normalize,
                speakers,
                suggest_terms,
            } => self.set_asr_settings(english, normalize, speakers, suggest_terms),
            Command::SetLivePartials { enabled } => self.set_live_partials(enabled),
            Command::SetRecognitionOptions {
                mode,
                primary_language,
            } => self.set_recognition_options(mode, primary_language),
            Command::SetChangeHistorySettings {
                editor_name,
                record_changes,
            } => self.set_change_history_settings(editor_name, record_changes),
            Command::SetKeyBindings { bindings } => self.set_key_bindings(bindings),
            Command::SetProjectKnownSpeakers { profile_ids } => {
                self.set_project_known_speakers(profile_ids.as_deref())
            }
            Command::SetHotwords { terms } => self.set_hotwords(terms),
            Command::SetProjectAsrSetting { setting, value } => {
                self.set_project_asr_setting(setting, value)
            }
            Command::SetProjectRecognitionMode { mode } => self.set_project_recognition_mode(mode),
            Command::SetProjectDictionaries { dictionary_ids } => {
                self.set_project_dictionaries(&dictionary_ids)
            }
            Command::CreateDictionary { name } => self.create_dictionary(&name),
            Command::RenameDictionary {
                dictionary_id,
                name,
            } => self.rename_dictionary(&dictionary_id, &name),
            Command::DeleteDictionary { dictionary_id } => self.delete_dictionary(&dictionary_id),
            Command::SetDictionaryTerms {
                dictionary_id,
                terms,
            } => self.set_dictionary_terms(&dictionary_id, terms),
            Command::AddDictionaryTerm {
                dictionary_id,
                term,
                alias,
            } => self.add_dictionary_term(&dictionary_id, term, alias),
            Command::ExportSettings { path, display } => {
                self.export_settings(&path, display.as_deref())
            }
            Command::ImportSettings { path } => self.import_settings(&path),
            Command::ExportKeyBindings { path } => self.export_key_bindings(&path),
            Command::ImportKeyBindings { path } => self.import_key_bindings(&path),
            Command::UpdateDictionaryTerm {
                dictionary_id,
                original,
                term,
            } => self.update_dictionary_term(&dictionary_id, original.as_deref(), term),
            Command::DeleteDictionaryTerm {
                dictionary_id,
                term,
            } => self.delete_dictionary_term(&dictionary_id, &term),
            Command::RequestDictionaryTerms { dictionary_id } => {
                self.dictionary_terms(&dictionary_id)
            }
            Command::SetDictionaryCategories {
                dictionary_id,
                categories,
                terms,
            } => self.set_dictionary_categories(&dictionary_id, &categories, terms),
            Command::TransferDictionaryTerms {
                dictionary_id,
                target_dictionary_id,
                terms,
                mode,
            } => {
                self.transfer_dictionary_terms(&dictionary_id, &target_dictionary_id, &terms, mode)
            }
            Command::ImportDictionaryCsv {
                dictionary_id,
                source,
                replace,
            } => self.import_dictionary_csv(&dictionary_id, &source, replace),
            _ => unreachable!("設定のコマンドではない"),
        }
    }

    /// `SetAsrSettings`。
    pub fn set_asr_settings(
        &mut self,
        english: Option<bool>,
        normalize: Option<bool>,
        speakers: Option<bool>,
        suggest_terms: Option<bool>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        if english == Some(true)
            && let Some(reason) = &self.settings.english_unavailable
        {
            return rejected(
                RejectCode::FeatureUnavailable,
                tr!("appSettings.setAsrSettings", reason = reason),
            );
        }
        let mut events = Vec::new();
        if let Some(english) = english
            && english != self.settings.english
        {
            self.settings.english = english;
            events.extend(self.settings.persist(ENGLISH, &english));
            self.settings.changed = true;
        }
        if let Some(normalize) = normalize
            && normalize != self.settings.normalize
        {
            self.settings.normalize = normalize;
            events.extend(self.settings.persist(NORMALIZE, &normalize));
            self.settings.changed = true;
        }
        if let Some(speakers) = speakers
            && speakers != self.settings.speakers
        {
            self.settings.speakers = speakers;
            events.extend(self.settings.persist(SPEAKERS, &speakers));
            self.settings.changed = true;
        }
        if let Some(suggest) = suggest_terms
            && suggest != self.settings.suggest_terms
        {
            self.settings.suggest_terms = suggest;
            events.extend(self.settings.persist(SUGGEST_TERMS, &suggest));
            self.settings.changed = true;
        }
        (CommandResult::Accepted, events)
    }

    /// `SetLivePartials`。エンジンへはアクターが伝える（作り直さない）。
    pub fn set_live_partials(&mut self, enabled: bool) -> (CommandResult, Vec<CoreEvent>) {
        if enabled == self.settings.live_partials {
            return (CommandResult::Accepted, Vec::new());
        }
        let mut events = self.settings.persist(LIVE_PARTIALS, &enabled);
        events.extend(self.use_live_partials(enabled));
        self.settings.changed = true;
        (CommandResult::Accepted, events)
    }

    /// 認識経過表示の値を替える。無効にしたら、出ている途中の文字も消す。
    pub(crate) fn use_live_partials(&mut self, enabled: bool) -> Vec<CoreEvent> {
        self.settings.live_partials = enabled;
        if enabled {
            Vec::new()
        } else {
            self.clear_partial()
        }
    }

    pub fn live_partials(&self) -> bool {
        self.settings.live_partials
    }

    /// `SetChangeHistorySettings`。空の名前は OS のログイン名に戻す。
    pub fn set_change_history_settings(
        &mut self,
        editor_name: Option<String>,
        record_changes: Option<bool>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let name = editor_name.map(|n| n.trim().to_owned());
        if let Some(name) = &name
            && (name.contains(['\n', '\r']) || name.chars().count() > MAX_EDITOR_NAME_CHARS)
        {
            return rejected(
                RejectCode::InvalidSetting,
                tr!(
                    "appSettings.setChangeHistorySettings",
                    max_editor_name_chars = MAX_EDITOR_NAME_CHARS
                ),
            );
        }
        let mut events = Vec::new();
        if let Some(name) = name {
            let next = (!name.is_empty()).then_some(name);
            if next != self.settings.editor_name {
                events.extend(
                    self.settings
                        .persist(EDITOR_NAME, &next.clone().unwrap_or_default()),
                );
                self.settings.editor_name = next;
                self.settings.changed = true;
            }
        }
        if let Some(record) = record_changes
            && record != self.settings.record_changes
        {
            self.settings.record_changes = record;
            events.extend(self.settings.persist(RECORD_CHANGES, &record));
            self.settings.changed = true;
        }
        (CommandResult::Accepted, events)
    }

    /// `SetRecognitionOptions`。使えない主言語は拒否する（何も変えない）。
    pub fn set_recognition_options(
        &mut self,
        mode: Option<RecognitionMode>,
        primary_language: Option<String>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        if let Some(code) = &primary_language
            && let Some(reason) = language_unavailable(code)
        {
            return rejected(
                RejectCode::FeatureUnavailable,
                tr!("appSettings.setRecognitionOptions", reason = reason),
            );
        }
        let mut events = Vec::new();
        if let Some(mode) = mode
            && mode != self.settings.recognition_mode
        {
            self.settings.recognition_mode = mode;
            events.extend(self.settings.persist(RECOGNITION_MODE, &mode));
            self.settings.changed = true;
        }
        if let Some(code) = primary_language
            && code != self.settings.primary_language
        {
            events.extend(self.settings.persist(PRIMARY_LANGUAGE, &code));
            self.settings.primary_language = code;
            self.settings.changed = true;
        }
        (CommandResult::Accepted, events)
    }

    /// プロジェクトの認識モードの上書き（.vdoc の値。知らない値は無いものとする）。
    pub(crate) fn project_recognition_mode(&self) -> Option<RecognitionMode> {
        match self.project.settings.recognition_mode.as_deref()? {
            "auto" => Some(RecognitionMode::Auto),
            "mix" => Some(RecognitionMode::Mix),
            "separate" => Some(RecognitionMode::Separate),
            _ => None,
        }
    }

    /// 実際に使う認識モード（プロジェクトの上書き、無ければアプリ共通）。
    pub fn effective_recognition_mode(&self) -> RecognitionMode {
        self.project_recognition_mode()
            .unwrap_or(self.settings.recognition_mode)
    }

    /// `SetProjectRecognitionMode`。
    pub fn set_project_recognition_mode(
        &mut self,
        mode: Option<RecognitionMode>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let value = mode.map(|m| {
            match m {
                RecognitionMode::Auto => "auto",
                RecognitionMode::Mix => "mix",
                RecognitionMode::Separate => "separate",
            }
            .to_owned()
        });
        if self.project.settings.recognition_mode == value {
            return (CommandResult::Accepted, Vec::new());
        }
        self.project.settings.recognition_mode = value;
        self.project_settings_changed();
        self.mark_changed();
        (CommandResult::Accepted, vec![self.project_event()])
    }

    /// `SetProjectAsrSetting`。
    pub fn set_project_asr_setting(
        &mut self,
        setting: ProjectAsrSetting,
        value: Option<bool>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        if setting == ProjectAsrSetting::English
            && value == Some(true)
            && let Some(reason) = &self.settings.english_unavailable
        {
            return rejected(
                RejectCode::FeatureUnavailable,
                tr!("appSettings.setAsrSettings", reason = reason),
            );
        }
        let slot = match setting {
            ProjectAsrSetting::English => &mut self.project.settings.english,
            ProjectAsrSetting::Normalize => &mut self.project.settings.normalize,
            ProjectAsrSetting::Speakers => &mut self.project.settings.speakers,
        };
        if *slot == value {
            return (CommandResult::Accepted, Vec::new());
        }
        *slot = value;
        self.project_settings_changed();
        self.mark_changed();
        (CommandResult::Accepted, vec![self.project_event()])
    }

    /// `SetProjectDictionaries`。この PC に無い辞書は、すでに選ばれているものに限り残せる。
    pub fn set_project_dictionaries(&mut self, ids: &[String]) -> (CommandResult, Vec<CoreEvent>) {
        if ids.len() > vdoc::MAX_PROJECT_DICTIONARIES {
            return rejected(
                RejectCode::InvalidSetting,
                tr!(
                    "appSettings.setProjectDictionaries",
                    max_project_dictionaries = vdoc::MAX_PROJECT_DICTIONARIES
                ),
            );
        }
        let mut refs: Vec<vdoc::DictionaryRef> = Vec::new();
        for id in ids {
            if refs.iter().any(|r| r.id == *id) {
                return rejected(
                    RejectCode::InvalidSetting,
                    tr!("appSettings.setProjectDictionaries2"),
                );
            }
            let here = self.settings.dictionaries.iter().find(|d| d.id == *id);
            let known = self
                .project
                .settings
                .dictionaries
                .iter()
                .find(|r| r.id == *id);
            match (here, known) {
                (Some(d), _) if d.common => {
                    return rejected(
                        RejectCode::InvalidSetting,
                        tr!("appSettings.setProjectDictionaries3"),
                    );
                }
                (Some(d), _) => refs.push(vdoc::DictionaryRef {
                    id: d.id.clone(),
                    name: d.name.clone(),
                }),
                (None, Some(r)) => refs.push(r.clone()),
                (None, None) => {
                    return rejected(
                        RejectCode::UnknownItem,
                        tr!("appSettings.setProjectDictionaries4"),
                    );
                }
            }
        }
        if refs == self.project.settings.dictionaries {
            return (CommandResult::Accepted, Vec::new());
        }
        self.project.settings.dictionaries = refs;
        self.project_settings_changed();
        self.mark_changed();
        (CommandResult::Accepted, vec![self.project_event()])
    }

    /// `SetProjectKnownSpeakers`。この PC の声紋ストアに居ない人は、すでに選ばれているものに限り残せる。
    pub fn set_project_known_speakers(
        &mut self,
        ids: Option<&[String]>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let known = match ids {
            None => None,
            Some(ids) => {
                if ids.len() > vdoc::MAX_PROJECT_DICTIONARIES {
                    return rejected(
                        RejectCode::InvalidSetting,
                        tr!(
                            "appSettings.setProjectKnownSpeakers",
                            max_project_dictionaries = vdoc::MAX_PROJECT_DICTIONARIES
                        ),
                    );
                }
                let profiles = self.voiceprint_profiles();
                let before = self
                    .project
                    .settings
                    .known_speakers
                    .clone()
                    .unwrap_or_default();
                let mut refs: Vec<vdoc::DictionaryRef> = Vec::new();
                for id in ids {
                    if refs.iter().any(|r| r.id == *id) {
                        return rejected(
                            RejectCode::InvalidSetting,
                            tr!("appSettings.setProjectKnownSpeakers2"),
                        );
                    }
                    if let Some(p) = profiles.iter().find(|p| p.id == *id) {
                        refs.push(vdoc::DictionaryRef {
                            id: p.id.clone(),
                            name: p.display_name.clone(),
                        });
                    } else if let Some(r) = before.iter().find(|r| r.id == *id) {
                        refs.push(r.clone());
                    } else {
                        return rejected(
                            RejectCode::UnknownVoiceprint,
                            tr!("appSettings.setProjectKnownSpeakers3"),
                        );
                    }
                }
                Some(refs)
            }
        };
        if known == self.project.settings.known_speakers {
            return (CommandResult::Accepted, Vec::new());
        }
        self.project.settings.known_speakers = known;
        self.settings.changed = true;
        self.mark_changed();
        (CommandResult::Accepted, vec![self.project_event()])
    }

    /// `SetHotwords`。
    pub fn set_hotwords(&mut self, terms: Vec<String>) -> (CommandResult, Vec<CoreEvent>) {
        if let Err(message) = check_hotwords(&terms) {
            return rejected(RejectCode::InvalidSetting, message);
        }
        if terms == self.settings.hotwords {
            return (CommandResult::Accepted, Vec::new());
        }
        let events = self.settings.persist(HOTWORDS, &terms);
        self.settings.hotwords = terms;
        self.settings.rejected.clear();
        self.settings.hotwords_version += 1;
        self.settings.changed = true;
        (CommandResult::Accepted, events)
    }

    pub(crate) fn refresh_dictionaries(&mut self, content_changed: bool) {
        if let Some(store) = &self.settings.store {
            self.settings.dictionaries = store.dictionaries().unwrap_or_default();
        }
        self.settings.dictionaries_changed = true;
        self.settings.db_written = true;
        // プロジェクトの辞書の名前・有無の表示も変わる。
        self.settings.changed = true;
        if content_changed {
            self.settings.dictionary_version += 1;
        }
    }

    fn with_store<T>(
        &mut self,
        f: impl FnOnce(&mut Store) -> Result<T, StoreError>,
    ) -> Result<T, (CommandResult, Vec<CoreEvent>)> {
        let Some(store) = self.settings.store.as_mut() else {
            return Err(rejected(
                RejectCode::FeatureUnavailable,
                tr!("appSettings.withStore"),
            ));
        };
        f(store).map_err(|e| store_rejection(&e))
    }

    /// `CreateDictionary`。
    pub fn create_dictionary(&mut self, name: &str) -> (CommandResult, Vec<CoreEvent>) {
        match self.with_store(|s| s.create_dictionary(name)) {
            Ok(_) => {
                self.refresh_dictionaries(false);
                (CommandResult::Accepted, Vec::new())
            }
            Err(rejection) => rejection,
        }
    }

    /// `RenameDictionary`。
    pub fn rename_dictionary(&mut self, id: &str, name: &str) -> (CommandResult, Vec<CoreEvent>) {
        match self.with_store(|s| s.rename_dictionary(id, name)) {
            Ok(()) => {
                self.refresh_dictionaries(false);
                (CommandResult::Accepted, Vec::new())
            }
            Err(rejection) => rejection,
        }
    }

    /// `DeleteDictionary`。
    pub fn delete_dictionary(&mut self, id: &str) -> (CommandResult, Vec<CoreEvent>) {
        match self.with_store(|s| s.delete_dictionary(id)) {
            Ok(()) => {
                self.refresh_dictionaries(true);
                (CommandResult::Accepted, Vec::new())
            }
            Err(rejection) => rejection,
        }
    }

    /// `SetDictionaryTerms`。
    pub fn set_dictionary_terms(
        &mut self,
        id: &str,
        terms: Vec<DictionaryTerm>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let terms: Vec<Term> = terms.into_iter().map(from_view).collect();
        match self.with_store(|s| s.set_terms(id, &terms)) {
            Ok(()) => {
                self.refresh_dictionaries(true);
                // 件数だけでなく語の行も返す。返さないと画面は離れて戻るまで古いままになる。
                (CommandResult::Accepted, self.dictionary_terms_event(id))
            }
            Err(rejection) => rejection,
        }
    }

    /// `UpdateDictionaryTerm`。`original` の語を置き換える（無ければ末尾に足す）。辞書の規則
    /// （同じ用語の重複など）に合わなければ何も変えない。変えた後の語の一覧を返す。
    pub fn update_dictionary_term(
        &mut self,
        id: &str,
        original: Option<&str>,
        term: DictionaryTerm,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let term = from_view(term);
        self.edit_terms(id, |terms| {
            match original {
                Some(original) => {
                    let Some(slot) = terms.iter_mut().find(|t| t.term == original) else {
                        return Err(tr!("appSettings.updateDictionaryTerm", original = original));
                    };
                    *slot = term;
                }
                None => terms.push(term),
            }
            Ok(())
        })
    }

    /// `DeleteDictionaryTerm`。変えた後の語の一覧を返す。
    pub fn delete_dictionary_term(
        &mut self,
        id: &str,
        term: &str,
    ) -> (CommandResult, Vec<CoreEvent>) {
        self.edit_terms(id, |terms| {
            let before = terms.len();
            terms.retain(|t| t.term != term);
            if terms.len() == before {
                return Err(tr!("appSettings.deleteDictionaryTerm", term = term));
            }
            Ok(())
        })
    }

    /// 辞書の語を読み、`edit` で変えて書き戻す（1 語の操作）。
    fn edit_terms(
        &mut self,
        id: &str,
        edit: impl FnOnce(&mut Vec<Term>) -> Result<(), String>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let mut missing = None;
        let result = self.with_store(|s| {
            let mut terms = s.terms(id)?;
            if let Err(message) = edit(&mut terms) {
                missing = Some(message);
                return Ok(None);
            }
            s.set_terms(id, &terms)?;
            Ok(Some(terms))
        });
        match result {
            Ok(Some(_)) => {
                self.refresh_dictionaries(true);
                (CommandResult::Accepted, self.dictionary_terms_event(id))
            }
            Ok(None) => rejected(RejectCode::UnknownItem, missing.unwrap_or_default()),
            Err(rejection) => rejection,
        }
    }

    /// `AddDictionaryTerm`。同じ用語があれば別名を加え、無ければ語を足す（規則は辞書と同じ）。
    pub fn add_dictionary_term(
        &mut self,
        id: &str,
        term: String,
        alias: Option<String>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let alias = alias.filter(|a| !a.is_empty() && *a != term);
        let result = self.with_store(|s| {
            let mut terms = s.terms(id)?;
            match terms.iter_mut().find(|t| t.term == term) {
                Some(existing) => match alias {
                    Some(alias) if !existing.aliases.contains(&alias) => {
                        existing.aliases.push(alias);
                    }
                    _ => return Ok(false),
                },
                None => terms.push(Term {
                    term,
                    reading: None,
                    aliases: alias.into_iter().collect(),
                    boost: None,
                    category: None,
                }),
            }
            s.set_terms(id, &terms)?;
            Ok(true)
        });
        match result {
            Ok(changed) => {
                let events = if changed {
                    self.refresh_dictionaries(true);
                    self.dictionary_terms_event(id)
                } else {
                    Vec::new()
                };
                (CommandResult::Accepted, events)
            }
            Err(rejection) => rejection,
        }
    }

    /// 今の語の一覧。読めなければ空（保存自体は成功している）。
    fn dictionary_terms_event(&mut self, id: &str) -> Vec<CoreEvent> {
        self.read_dictionary_terms(id)
            .map(|event| vec![event])
            .unwrap_or_default()
    }

    /// 語と登録カテゴリを読んで `DictionaryTerms` にする。
    fn read_dictionary_terms(
        &mut self,
        id: &str,
    ) -> Result<CoreEvent, (CommandResult, Vec<CoreEvent>)> {
        self.with_store(|s| {
            Ok(CoreEvent::DictionaryTerms {
                dictionary_id: id.to_owned(),
                terms: s.terms(id)?.into_iter().map(to_view).collect(),
                categories: s.categories(id)?,
            })
        })
    }

    /// `RequestDictionaryTerms`。
    pub fn dictionary_terms(&mut self, id: &str) -> (CommandResult, Vec<CoreEvent>) {
        match self.read_dictionary_terms(id) {
            Ok(event) => (CommandResult::Accepted, vec![event]),
            Err(rejection) => rejection,
        }
    }

    /// `SetDictionaryCategories`。`terms` があれば語も同時に置き換える。
    pub fn set_dictionary_categories(
        &mut self,
        id: &str,
        categories: &[String],
        terms: Option<Vec<DictionaryTerm>>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let terms: Option<Vec<Term>> = terms.map(|t| t.into_iter().map(from_view).collect());
        match self.with_store(|s| s.set_categories(id, categories, terms.as_deref())) {
            Ok(()) => {
                if terms.is_some() {
                    self.refresh_dictionaries(true);
                }
                (CommandResult::Accepted, self.dictionary_terms_event(id))
            }
            Err(rejection) => rejection,
        }
    }

    /// `TransferDictionaryTerms`。選んだ語をほかの辞書へ移す・写す。
    pub fn transfer_dictionary_terms(
        &mut self,
        id: &str,
        target: &str,
        names: &[String],
        mode: TermTransferMode,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let remove = mode == TermTransferMode::Move;
        let summary = match self.with_store(|s| s.transfer_terms(id, target, names, remove)) {
            Ok(summary) => summary,
            Err(rejection) => return rejection,
        };
        self.refresh_dictionaries(true);
        let name = self
            .settings
            .dictionaries
            .iter()
            .find(|d| d.id == target)
            .map_or_else(
                || tr!("appSettings.transferDictionaryTerms").to_owned(),
                |d| format!("「{}」", d.name),
            );
        let verb = if remove {
            tr!("appSettings.transferDictionaryTerms2")
        } else {
            tr!("appSettings.transferDictionaryTerms3")
        };
        let mut events = self.dictionary_terms_event(id);
        events.push(CoreEvent::Notice {
            level: NoticeLevel::Info,
            code: "dictionaryTermsTransferred".into(),
            message: tr!(
                "appSettings.transferDictionaryTerms4",
                replaced = summary.added + summary.replaced,
                name = name,
                verb = verb,
                added = summary.added,
                replaced2 = summary.replaced
            ),
        });
        (CommandResult::Accepted, events)
    }

    /// `ImportDictionaryCsv`。
    pub fn import_dictionary_csv(
        &mut self,
        id: &str,
        source: &CsvSource,
        replace: bool,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let text = match source {
            CsvSource::Path { path } => crate::dictionary_csv::read_path(Path::new(path)),
            CsvSource::Text { text } => {
                if text.len() as u64 > crate::dictionary_csv::MAX_CSV_BYTES {
                    Err(tr!("appSettings.importDictionaryCsv").into())
                } else {
                    Ok(text.clone())
                }
            }
        };
        let incoming = match text.and_then(|t| crate::dictionary_csv::parse(&t)) {
            Ok(terms) => terms,
            Err(message) => return rejected(RejectCode::InvalidSetting, message),
        };
        let count = incoming.len();
        let mut summary = store::TransferSummary::default();
        let result = self.with_store(|s| {
            let mut terms = if replace { Vec::new() } else { s.terms(id)? };
            summary = store::merge_terms(&mut terms, incoming);
            s.set_terms(id, &terms)
        });
        if let Err(rejection) = result {
            return rejection;
        }
        self.refresh_dictionaries(true);
        let message = if replace {
            tr!("appSettings.importDictionaryCsv2", count = count)
        } else {
            tr!(
                "appSettings.importDictionaryCsv3",
                count = count,
                added = summary.added,
                replaced = summary.replaced
            )
        };
        let mut events = self.dictionary_terms_event(id);
        events.push(CoreEvent::Notice {
            level: NoticeLevel::Info,
            code: "dictionaryCsvImported".into(),
            message,
        });
        (CommandResult::Accepted, events)
    }
}
