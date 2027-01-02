//! 設定のインポート／エクスポート（P7, 基本仕様 16.19.8）。
//!
//! - 形式は JSON（`format = "desktop-asr-settings"`, `version = 1`）。ASR 設定、ホットワード、保存と
//!   バックアップの間隔、変更履歴を記録するか、UI の表示の好み（`display`、中身は UI が確かめる）を入れる。
//! - 辞書は CSV、キーの割り当ては `key_bindings` が別のファイルにする。以前の版のファイルには辞書も
//!   入っているので、取り込みでは今も読む。
//! - 声紋（ライブラリの暗号化ストア、PC・ユーザーに結び付く）、プロジェクトの設定（.vdoc の中）、
//!   録音の入力機器（PC ごとに違う）、編集者名（人ごとに違う）は入れない。
//! - 取り込みは全体を確かめてから、1 つのトランザクションで消さずに合わせる。設定の値は置き換え、
//!   ホットワードは足し、辞書は名前で合わせて語を足す（`Store::import`）。
//! - ファイルは小さいので、コアのスレッドで読み書きする（16 MiB まで）。

use messages::tr;
use std::fmt::Write as _;
use std::path::Path;

use contract::{CommandResult, CoreEvent, NoticeLevel, RecognitionMode, RejectCode};
use serde::{Deserialize, Serialize};
use store::{ImportedDictionary, Term};

use crate::backup::{valid_autosave_minutes, valid_backup_minutes};
use crate::core::Core;
use crate::replacing::write_atomically;
use crate::settings::{
    AUTOSAVE_MINUTES, BACKUP_MINUTES, ENGLISH, HOTWORDS, LIVE_PARTIALS, MAX_HOTWORDS, NORMALIZE,
    PRIMARY_LANGUAGE, RECOGNITION_MODE, RECORD_CHANGES, SPEAKERS, SUGGEST_TERMS, check_hotwords,
    language_unavailable,
};

pub(crate) const FORMAT: &str = "desktop-asr-settings";
pub(crate) const VERSION: u32 = 1;
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingsFile {
    format: String,
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    exported_by: Option<String>,
    #[serde(default)]
    asr: AsrPart,
    #[serde(default)]
    hotwords: Vec<String>,
    #[serde(default)]
    save: SavePart,
    #[serde(default)]
    history: HistoryPart,
    /// UI の表示の好み（JSON のオブジェクト）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display: Option<serde_json::Map<String, serde_json::Value>>,
    /// 以前の版のファイルにだけある。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dictionaries: Vec<DictionaryPart>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavePart {
    /// 自動保存の間隔（分）。0 はしない。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    autosave_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backup_minutes: Option<u32>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryPart {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    record_changes: Option<bool>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AsrPart {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    english: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    normalize: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    speakers: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    suggest_terms: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    live_partials: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recognition_mode: Option<RecognitionMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    primary_language: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DictionaryPart {
    name: String,
    #[serde(default)]
    common: bool,
    #[serde(default)]
    terms: Vec<TermPart>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TermPart {
    term: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reading: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    aliases: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    boost: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    category: Option<String>,
}

/// 拒否（コマンドの結果）。
pub(crate) type Rejection = (CommandResult, Vec<CoreEvent>);

pub(crate) fn rejected(
    code: RejectCode,
    message: impl Into<String>,
) -> (CommandResult, Vec<CoreEvent>) {
    (CommandResult::rejected(code, message), Vec::new())
}

/// 書き出したファイルを読み、種類（`format`）と版を確かめる。
pub(crate) fn read_versioned<T: serde::de::DeserializeOwned>(
    path: &Path,
    format: &str,
    version: u32,
) -> Result<T, Rejection> {
    let size = std::fs::metadata(path)
        .map_err(|e| {
            rejected(
                RejectCode::FileAccess,
                tr!("appSettingsFile.readVersioned", e = e),
            )
        })?
        .len();
    if size > MAX_FILE_BYTES {
        return Err(rejected(
            RejectCode::InvalidSetting,
            tr!("appSettingsFile.readVersioned2"),
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| {
        rejected(
            RejectCode::FileAccess,
            tr!("appSettingsFile.readVersioned", e = e),
        )
    })?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| {
        rejected(
            RejectCode::InvalidSetting,
            tr!("appSettingsFile.readVersioned3"),
        )
    })?;
    if value.get("format").and_then(|f| f.as_str()) != Some(format) {
        return Err(rejected(
            RejectCode::InvalidSetting,
            tr!("appSettingsFile.readVersioned4"),
        ));
    }
    match value.get("version").and_then(serde_json::Value::as_u64) {
        Some(v) if v == u64::from(version) => {}
        Some(v) if v > u64::from(version) => {
            return Err(rejected(
                RejectCode::InvalidSetting,
                tr!("appSettingsFile.readVersioned5", v = v),
            ));
        }
        _ => {
            return Err(rejected(
                RejectCode::InvalidSetting,
                tr!("appSettingsFile.readVersioned6"),
            ));
        }
    }
    serde_json::from_value(value).map_err(|e| {
        rejected(
            RejectCode::InvalidSetting,
            tr!("appSettingsFile.readVersioned7", e = e),
        )
    })
}

/// 取り込む前に全体を確かめる（今のホットワードに足した一覧と、取り込む辞書）。
fn prepare(
    file: &mut SettingsFile,
    current: &[String],
) -> Result<(Vec<String>, Vec<ImportedDictionary>), Rejection> {
    // ホットワードは今の一覧に足す。
    let mut hotwords = current.to_vec();
    for word in &file.hotwords {
        if !hotwords.contains(word) {
            hotwords.push(word.clone());
        }
    }
    if let Err(message) = check_hotwords(&hotwords) {
        return Err(rejected(
            RejectCode::InvalidSetting,
            tr!(
                "appSettingsFile.prepare",
                max_hotwords = MAX_HOTWORDS,
                message = message
            ),
        ));
    }
    if file
        .save
        .backup_minutes
        .is_some_and(|m| !valid_backup_minutes(m))
        || file
            .save
            .autosave_minutes
            .is_some_and(|m| m != 0 && !valid_autosave_minutes(m))
    {
        return Err(rejected(
            RejectCode::InvalidSetting,
            tr!("appSettingsFile.prepare2"),
        ));
    }
    let mut common_seen = false;
    let mut names = std::collections::HashSet::new();
    for d in &file.dictionaries {
        if d.common {
            if std::mem::replace(&mut common_seen, true) {
                return Err(rejected(
                    RejectCode::InvalidSetting,
                    tr!("appSettingsFile.prepare3"),
                ));
            }
        } else if !names.insert(d.name.as_str()) {
            return Err(rejected(
                RejectCode::InvalidSetting,
                tr!("appSettingsFile.prepare4", d = d.name),
            ));
        }
    }
    let dictionaries: Vec<ImportedDictionary> = std::mem::take(&mut file.dictionaries)
        .into_iter()
        .map(|d| ImportedDictionary {
            name: d.name,
            common: d.common,
            terms: d
                .terms
                .into_iter()
                .map(|t| Term {
                    term: t.term,
                    reading: t.reading,
                    aliases: t.aliases,
                    boost: t.boost,
                    category: t.category,
                })
                .collect(),
        })
        .collect();
    Ok((hotwords, dictionaries))
}

/// 取り込んだ結果の知らせ。`summary` は、ファイルに辞書があったときだけ。
fn imported_message(summary: Option<&store::ImportSummary>, skipped: &[&str]) -> String {
    let mut message = String::from(tr!("appSettingsFile.importedMessage"));
    if let Some(summary) = summary {
        let _ = write!(
            message,
            "{}",
            tr!(
                "appSettingsFile.importedMessage2",
                created_dictionaries = summary.created_dictionaries,
                added_terms = summary.added_terms,
                merged_terms = summary.merged_terms
            )
        );
    }
    message.push('。');
    if !skipped.is_empty() {
        message.push_str(tr!("appSettingsFile.importedMessage3"));
        message.push_str(&skipped.join("、"));
        message.push('。');
    }
    message
}

impl Core {
    /// 取り込んだ保存とバックアップの間隔を使う（保存は済んでいる）。
    fn apply_save_part(&mut self, save: &SavePart) -> Option<CoreEvent> {
        if save.autosave_minutes.is_none() && save.backup_minutes.is_none() {
            return None;
        }
        if let Some(minutes) = save.autosave_minutes {
            if self.backups.autosave_minutes.is_none() {
                // 有効にしたときから数える。
                self.backups.last_save = std::time::Instant::now();
            }
            self.backups.autosave_minutes = (minutes != 0).then_some(minutes);
        }
        if let Some(minutes) = save.backup_minutes {
            self.backups.interval_minutes = minutes;
        }
        Some(self.backups_event())
    }

    /// `ExportSettings`。
    pub fn export_settings(
        &mut self,
        path: &str,
        display: Option<&str>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let display = match display.map(serde_json::from_str).transpose() {
            Ok(display) => display,
            Err(e) => {
                return rejected(
                    RejectCode::InvalidSetting,
                    tr!("appSettingsFile.exportSettings", e = e),
                );
            }
        };
        let stamp = crate::project::app_stamp();
        let s = &self.settings;
        let file = SettingsFile {
            format: FORMAT.into(),
            version: VERSION,
            exported_by: Some(format!("{} {}", stamp.app, stamp.version)),
            asr: AsrPart {
                english: Some(s.english),
                normalize: Some(s.normalize),
                speakers: Some(s.speakers),
                suggest_terms: Some(s.suggest_terms),
                live_partials: Some(s.live_partials),
                recognition_mode: Some(s.recognition_mode),
                primary_language: Some(s.primary_language.clone()),
            },
            hotwords: s.hotwords.clone(),
            save: SavePart {
                autosave_minutes: Some(self.backups.autosave_minutes.unwrap_or(0)),
                backup_minutes: Some(self.backups.interval_minutes),
            },
            history: HistoryPart {
                record_changes: Some(s.record_changes),
            },
            display,
            dictionaries: Vec::new(),
        };
        let json = match serde_json::to_vec_pretty(&file) {
            Ok(json) => json,
            Err(e) => return rejected(RejectCode::FileAccess, e.to_string()),
        };
        match write_atomically(Path::new(path), &json) {
            Ok(()) => (
                CommandResult::Accepted,
                vec![CoreEvent::Notice {
                    level: NoticeLevel::Info,
                    code: "settingsExported".into(),
                    message: tr!("appSettingsFile.exportSettings2").into(),
                }],
            ),
            Err(e) => rejected(
                RejectCode::FileAccess,
                tr!("appSettingsFile.exportSettings3", e = e),
            ),
        }
    }

    /// `ImportSettings`。
    #[allow(clippy::too_many_lines)] // 文言の引数を改行して書く分だけ長い
    pub fn import_settings(&mut self, path: &str) -> (CommandResult, Vec<CoreEvent>) {
        let mut file = match read_versioned::<SettingsFile>(Path::new(path), FORMAT, VERSION) {
            Ok(file) => file,
            Err(rejection) => return rejection,
        };
        let had_dictionaries = !file.dictionaries.is_empty();
        let (hotwords, dictionaries) = match prepare(&mut file, &self.settings.hotwords) {
            Ok(prepared) => prepared,
            Err(rejection) => return rejection,
        };
        // 英語モデルの無い PC では英語認識を有効にしない（ほかは取り込む）。
        let mut skipped = Vec::new();
        let english = match file.asr.english {
            Some(true) if self.settings.english_unavailable.is_some() => {
                skipped.push(tr!("appSettingsFile.importSettings"));
                None
            }
            english => english,
        };
        let primary_language = file.asr.primary_language.take().filter(|code| {
            let usable = language_unavailable(code).is_none();
            if !usable {
                skipped.push(tr!("appSettingsFile.importSettings2"));
            }
            usable
        });
        let mut values: Vec<(&str, serde_json::Value)> = Vec::new();
        for (key, value) in [
            (ENGLISH, english),
            (NORMALIZE, file.asr.normalize),
            (SPEAKERS, file.asr.speakers),
            (SUGGEST_TERMS, file.asr.suggest_terms),
            (LIVE_PARTIALS, file.asr.live_partials),
            (RECORD_CHANGES, file.history.record_changes),
        ] {
            if let Some(value) = value {
                values.push((key, serde_json::Value::Bool(value)));
            }
        }
        for (key, minutes) in [
            (AUTOSAVE_MINUTES, file.save.autosave_minutes),
            (BACKUP_MINUTES, file.save.backup_minutes),
        ] {
            if let Some(minutes) = minutes {
                values.push((key, serde_json::json!(minutes)));
            }
        }
        if let Some(mode) = file.asr.recognition_mode {
            values.push((RECOGNITION_MODE, serde_json::json!(mode)));
        }
        if let Some(code) = &primary_language {
            values.push((PRIMARY_LANGUAGE, serde_json::json!(code)));
        }
        let hotwords_changed = hotwords != self.settings.hotwords;
        if hotwords_changed {
            values.push((HOTWORDS, serde_json::json!(hotwords)));
        }
        let Some(store) = self.settings.store.as_mut() else {
            return rejected(
                RejectCode::FeatureUnavailable,
                tr!("appSettingsFile.importSettings3"),
            );
        };
        let summary = match store.import(&values, &dictionaries) {
            Ok(summary) => summary,
            Err(store::StoreError::Invalid(message)) => {
                return rejected(RejectCode::InvalidSetting, message);
            }
            Err(e) => return rejected(RejectCode::FileAccess, e.to_string()),
        };
        // 保存した値をそのまま使う。
        let s = &mut self.settings;
        s.english = english.unwrap_or(s.english);
        s.normalize = file.asr.normalize.unwrap_or(s.normalize);
        s.speakers = file.asr.speakers.unwrap_or(s.speakers);
        s.suggest_terms = file.asr.suggest_terms.unwrap_or(s.suggest_terms);
        s.recognition_mode = file.asr.recognition_mode.unwrap_or(s.recognition_mode);
        s.primary_language = primary_language.unwrap_or_else(|| s.primary_language.clone());
        s.record_changes = file.history.record_changes.unwrap_or(s.record_changes);
        if hotwords_changed {
            s.hotwords = hotwords;
            s.hotwords_version += 1;
        }
        s.changed = true;
        s.db_written = true;
        self.refresh_dictionaries(summary.added_terms + summary.merged_terms > 0);
        let mut events = Vec::new();
        let partials = file.asr.live_partials;
        events.extend(partials.map_or_else(Vec::new, |on| self.use_live_partials(on)));
        events.extend(self.apply_save_part(&file.save));
        if let Some(display) = file.display.take() {
            events.push(CoreEvent::DisplaySettingsImported {
                display: serde_json::Value::Object(display).to_string(),
            });
        }
        let message = imported_message(had_dictionaries.then_some(&summary), &skipped);
        events.push(CoreEvent::Notice {
            level: if skipped.is_empty() {
                NoticeLevel::Info
            } else {
                NoticeLevel::Warning
            },
            code: "settingsImported".into(),
            message,
        });
        (CommandResult::Accepted, events)
    }
}
