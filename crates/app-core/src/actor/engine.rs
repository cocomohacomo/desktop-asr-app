//! エンジンの作り直しとホットワードの反映（P7, 16.20.3・16.37.5）。
//!
//! - 英語認識・正文化・辞書が変わったら、録音・認識の無いときに [`EngineFactory`] で新しい
//!   エンジンを作り、置き換える。古いエンジンは別スレッドで止める（モデルの解放を待たない）。
//! - 新しいエンジンの報告には世代を付け、置き換えた後に古いエンジンから届いたものは捨てる。
//! - 新しい設定のエンジンが準備に失敗したら、前に動いた設定で作り直す（認識を失わない）。
//!   失敗した設定は、設定が変わるまで再び試さない。
//! - ホットワードは別スレッドで反映する（エンジンの準備が終わるまで待つことがある）。
//! - 録音中に増えた辞書の語は、エンジンを作り直すまでホットワードとして先に効かせる
//!   （ライブラリは辞書ファイルを起動時に読む。作り直しは録音が止んでから）。

use messages::tr;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use asr_adapter::{AsrError, Delivery, DurableEventJournal, JournalError, JournalOwner};
use contract::{CoreEvent, NoticeLevel, SettingsApply};

use super::{Actor, Message};
use crate::recognition::{EngineAvailability, Recognizer};
use crate::settings::EngineConfig;
use domain::JobId;

/// 認識器を作る部品（製品は ASR ライブラリの `LiveEngine`）。
pub trait EngineFactory: Send + Sync {
    /// 英語認識を使えない理由（英語モデルが無いなど）。
    fn english_unavailable(&self) -> Option<String>;
    /// 機能の状態（UX-14）。分からなければ空。
    fn features(&self) -> Vec<contract::FeatureEntry> {
        Vec::new()
    }
    /// 空きメモリ（MB）。測れなければ `None`（メモリによる制限をしない）。
    fn available_memory_mb(&self) -> Option<u64> {
        None
    }
    /// 設定どおりの認識器を作る。モデルの読み込みは裏で進め、待たずに戻る。
    /// 準備の完了・失敗は `sink` へ `Delivery::Ready` / `Delivery::Failed` で知らせる。
    fn create(
        &self,
        config: &EngineConfig,
        sink: Box<dyn FnMut(Delivery) + Send>,
    ) -> Result<Arc<dyn Recognizer>, String>;
    /// バッチ（ファイルの一括処理）用の認識器。画面に出さないので Partial を出さない
    /// 設定にできる（録音と同時に実時間の速さで供給するとき、Partial のデコードが CPU を取る）。
    /// 既定は [`Self::create`] と同じ。
    fn create_batch(
        &self,
        config: &EngineConfig,
        sink: Box<dyn FnMut(Delivery) + Send>,
    ) -> Result<Arc<dyn Recognizer>, String> {
        self.create(config, sink)
    }
}

/// 今の認識器（声紋のスレッドと共有する）。
pub(super) type SharedRecognizer = Arc<Mutex<Option<Arc<dyn Recognizer>>>>;

/// 認識イベントのジャーナル書き込み失敗を feeder と共有する停止シグナル。
#[derive(Clone, Default)]
pub(super) struct JournalFailureSignal {
    pub failed: Arc<AtomicBool>,
    pub stop: Arc<AtomicBool>,
    pub finalize_on_stop: Arc<AtomicBool>,
    pub accept_events: Arc<AtomicBool>,
}

#[derive(Debug, Clone)]
pub(super) struct JournalReceipt {
    pub journal_id: String,
    pub job: JobId,
    pub generation: u64,
    pub sequence: u64,
}

/// 認識 Job に結び付いた、イベント先行記録用のジャーナル。
pub(super) struct ActiveJournal {
    pub job: JobId,
    pub engine_generation: u64,
    pub generation: u64,
    pub journal: DurableEventJournal,
    pub journal_id: String,
    pub session_id: String,
    signal: JournalFailureSignal,
}

/// 認識イベントのジャーナルを置く場所。書く側と、検査・復旧で読む側が同じ場所を使う。
pub(super) fn journal_dir(asr_dir: &Path) -> PathBuf {
    asr_dir.join("events")
}

impl ActiveJournal {
    pub(super) fn open(
        asr_dir: &Path,
        project_id: &str,
        job: JobId,
        generation: u64,
        engine_generation: u64,
        signal: JournalFailureSignal,
    ) -> Result<Self, JournalError> {
        let owner = JournalOwner::new(project_id, job.to_string(), generation)?;
        let events_dir = journal_dir(asr_dir);
        std::fs::create_dir_all(&events_dir).map_err(JournalError::Io)?;
        let path = events_dir.join(format!("{project_id}-{job}-{generation:016x}.journal"));
        let journal = DurableEventJournal::open_owned(path, &owner)?;
        let journal_id = journal
            .journal_id()
            .ok_or(JournalError::OwnerRequired)?
            .to_owned();
        let session_id = journal
            .session_id()
            .ok_or(JournalError::SessionIdentityRequired)?
            .to_owned();
        Ok(Self {
            job,
            engine_generation,
            generation,
            journal,
            journal_id,
            session_id,
            signal,
        })
    }

    /// Semantic event を Actor mailbox へ送る前に永続化する。
    /// 書き込みに失敗した場合はイベントを成功扱いせず、Engine failure に置き換える。
    pub(super) fn fail(&self) {
        self.signal.failed.store(true, Ordering::Release);
        self.signal.stop.store(true, Ordering::Release);
        self.signal.finalize_on_stop.store(true, Ordering::Release);
    }

    /// Stop accepting semantic callbacks while holding the shared journal mutex.
    /// Call before draining so no durable event can arrive between the drain and terminal append.
    pub(super) fn stop_accepting_events(&self) {
        self.signal.accept_events.store(false, Ordering::Release);
    }

    /// Close callback acceptance and durably append the unique terminal boundary.
    pub(super) fn append_terminal(&mut self) -> Result<u64, JournalError> {
        if self.signal.failed.load(Ordering::Acquire) {
            return Err(JournalError::InvalidHeader {
                offset: self.journal.last_sequence(),
                reason: "failed journal cannot be marked terminal",
            });
        }
        self.stop_accepting_events();
        self.journal.append_terminal(self.generation)
    }

    pub(super) fn record_delivery(
        &mut self,
        delivery: Delivery,
    ) -> Option<(Delivery, Option<JournalReceipt>)> {
        match delivery {
            Delivery::Event(_)
                if self.signal.failed.load(Ordering::Acquire)
                    || !self.signal.accept_events.load(Ordering::Acquire) =>
            {
                None
            }
            Delivery::Event(event) => match self.journal.append(self.generation, &event) {
                Ok(sequence) => Some((
                    Delivery::Event(event),
                    Some(JournalReceipt {
                        journal_id: self.journal_id.clone(),
                        job: self.job,
                        generation: self.generation,
                        sequence,
                    }),
                )),
                Err(error) => {
                    self.signal.failed.store(true, Ordering::Release);
                    self.signal.stop.store(true, Ordering::Release);
                    self.signal.finalize_on_stop.store(true, Ordering::Release);
                    Some((
                        Delivery::Failed(AsrError::Load(tr!(
                            "appActorEngine.recordDelivery",
                            error = error
                        ))),
                        None,
                    ))
                }
            },
            other => Some((other, None)),
        }
    }
}

/// A semantic callback from an obsolete engine generation must never bypass
/// the active journal and reach the current Actor job without a receipt.
fn route_semantic_delivery(
    active: Option<&mut ActiveJournal>,
    engine_generation: u64,
    delivery: Delivery,
) -> Option<(Delivery, Option<JournalReceipt>)> {
    match active {
        Some(session) if session.engine_generation == engine_generation => {
            session.record_delivery(delivery)
        }
        Some(_) => None,
        // No journal means this is a non-journal path (for example rerecognition).
        None => Some((delivery, None)),
    }
}

pub(super) type SharedEventJournal = Arc<Mutex<Option<ActiveJournal>>>;

#[derive(Default)]
pub(super) struct EngineSlot {
    /// 作った認識器の世代（報告の照合）。
    generation: u64,
    /// 今の認識器の設定（外から渡された認識器なら `None`）。
    current: Option<EngineConfig>,
    /// 準備が終わり動いた設定（失敗したときに戻る先）。
    last_good: Option<EngineConfig>,
    /// 準備に失敗した設定（設定が変わるまで再び試さない）。
    failed: Option<EngineConfig>,
    /// エンジン用の辞書のファイル（辞書の版ごと）。
    dictionary: Option<(u64, Option<PathBuf>)>,
    /// 走っているエンジンの辞書にまだ無く、ホットワードで先に効かせる語。
    pending_terms: Vec<String>,
    /// `pending_terms` の元になった辞書ファイル。
    pending_from: Option<PathBuf>,
    /// 反映を頼んだホットワード（世代・版・先に効かせる辞書）。
    hotwords: Option<(u64, u64, Option<PathBuf>)>,
    /// いちばん新しく頼んだホットワードの番号（前に頼んだものを、後から反映しない）。
    hotwords_asked: Arc<AtomicU64>,
    /// 今の認識器へ 1 つずつ反映する順番待ち。
    hotwords_turn: Arc<Mutex<()>>,
    /// 伝えた認識経過表示（世代・値）。
    partials: Option<(u64, bool)>,
    pub(super) shared: SharedRecognizer,
    /// `EventPump` callback と Actor が共有する、現在の認識 Job の durable event journal。
    pub(super) journal: SharedEventJournal,
}

/// エンジン用の辞書のファイル名（中身から決める。同じ中身なら同じ名前）。
fn dictionary_name(json: &str) -> String {
    let mut hasher = DefaultHasher::new();
    json.hash(&mut hasher);
    format!("dictionary-{:016x}.json", hasher.finish())
}

/// 辞書を書く（一時ファイルから置き換える）。前の辞書のファイルは、`keep`（動いているエンジンや、
/// 失敗したときに戻る設定が使うもの）を残して消す。
fn write_dictionary(dir: &Path, json: &str, keep: &[PathBuf]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let name = dictionary_name(json);
    let path = dir.join(&name);
    if !path.exists() {
        let temp = dir.join(format!("{name}.tmp"));
        std::fs::write(&temp, json).map_err(|e| e.to_string())?;
        std::fs::rename(&temp, &path).map_err(|e| e.to_string())?;
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let file = entry.file_name();
            let file = file.to_string_lossy();
            if file.starts_with("dictionary-") && *file != *name && !keep.contains(&entry.path()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    Ok(path)
}

impl EngineSlot {
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }
}

impl Actor {
    /// 認識器が異常終了した: 中の状態を信用せず、録音・認識の無いときに同じ設定で作り直す。
    /// （`current` を外すと `maintain_engine` が作り直す。外から渡された認識器は作り直せない）
    pub(super) fn engine_panicked(&mut self, generation: u64) {
        if generation == self.engine.generation && self.services.engines.is_some() {
            self.engine.current = None;
        }
    }

    /// 認識器を替える（声紋のスレッドにも知らせる）。
    pub(super) fn set_recognizer(&mut self, recognizer: Option<Arc<dyn Recognizer>>) {
        if let Ok(mut shared) = self.engine.shared.lock() {
            shared.clone_from(&recognizer);
        }
        let old = std::mem::replace(&mut self.services.recognizer, recognizer);
        if let Some(old) = old {
            // 止めるとモデルの解放を待つので、アクターを塞がない。
            let _ = thread::Builder::new()
                .name("asr-release".into())
                .spawn(move || drop(old));
        }
    }

    /// エンジン用の辞書のファイル（辞書が変わったときだけ書き直す）。
    pub(super) fn engine_dictionary(&mut self) -> (Option<PathBuf>, Vec<CoreEvent>) {
        let version = self.core.dictionary_version();
        if let Some((v, path)) = &self.engine.dictionary
            && *v == version
        {
            return (path.clone(), Vec::new());
        }
        let mut events = Vec::new();
        // 準備に失敗したら `last_good` で作り直し、録音中は `current` の辞書と比べて増えた語を探す。
        let keep: Vec<PathBuf> = [&self.engine.last_good, &self.engine.current]
            .into_iter()
            .filter_map(|config| config.as_ref()?.dictionary.clone())
            .collect();
        let path = self.core.engine_dictionary().and_then(|json| {
            let dir = self
                .maintenance
                .asr_dir()
                .unwrap_or_else(|| std::env::temp_dir().join("desktop-asr"));
            write_dictionary(&dir, &json, &keep)
                .inspect_err(|e| {
                    events.push(CoreEvent::Notice {
                        level: NoticeLevel::Error,
                        code: "dictionaryNotWritten".into(),
                        message: tr!("appActorEngine.engineDictionary", e = e),
                    });
                })
                .ok()
        });
        self.engine.dictionary = Some((version, path.clone()));
        (path, events)
    }

    /// 求める設定と今のエンジンが違えば、録音・認識の無いときに作り直す。
    pub(super) fn maintain_engine(&mut self) {
        let mut events = Vec::new();
        if self.pending_start.is_none()
            && let Some(factory) = self.services.engines.clone()
        {
            // 録音・認識・開始バリア中はメモリやエンジン設定を差し替えない。
            if self.feeding.is_none() && self.recorder.is_none() {
                events.extend(
                    self.core
                        .set_available_memory(factory.available_memory_mb()),
                );
            }
            let (dictionary, written) = self.engine_dictionary();
            events.extend(written);
            self.note_dictionary_delta(dictionary.as_ref());
            let wanted = self.core.wanted_engine_config(dictionary);
            if self.engine.failed.as_ref() == Some(&wanted) {
                // 失敗した設定は、設定が変わるまで試さない（状態は失敗のまま）。
            } else if self.engine.current.as_ref() == Some(&wanted) {
                // 戻した設定がそのまま求める設定になった。
                if self.engine.failed.take().is_some()
                    && self.engine.last_good == self.engine.current
                {
                    self.core.set_engine_apply(SettingsApply::Applied);
                }
            } else if self.engine.current.as_ref() != Some(&wanted) {
                if self.feeding.is_some() || self.recorder.is_some() {
                    self.core.set_engine_apply(SettingsApply::WaitingForIdle);
                } else {
                    self.engine.failed = None;
                    events.extend(self.replace_engine(factory.as_ref(), wanted));
                }
            }
        }
        self.apply_partials();
        self.apply_hotwords();
        events.extend(self.core.take_settings_changes());
        self.broadcast(&events);
    }

    fn replace_engine(
        &mut self,
        factory: &dyn EngineFactory,
        config: EngineConfig,
    ) -> Vec<CoreEvent> {
        self.engine.generation += 1;
        let generation = self.engine.generation;
        if let Ok(mut active) = self.engine.journal.lock() {
            if let Some(session) = active.as_mut() {
                session.engine_generation = generation;
            }
        }
        let sender = self.sender.clone();
        let metrics = Arc::clone(&self.asr_metrics);
        let journal = Arc::clone(&self.engine.journal);
        let sink = Box::new(move |delivery| {
            let delivery = if matches!(&delivery, Delivery::Event(_)) {
                let mut active = journal
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                route_semantic_delivery(active.as_mut(), generation, delivery)
            } else {
                Some((delivery, None))
            };
            if let Some((delivery, receipt)) = delivery {
                super::asr_lane::send_asr(&sender, Some(generation), delivery, receipt, &metrics);
            }
        });
        // 前のエンジンを先に止める。解放は裏で進むので、2 つのモデルを同時に持たないよう、
        // 部品の側が前の解放を待ってから読み込む（`asr_adapter::EngineTurn`）。
        self.set_recognizer(None);
        match factory.create(&config, sink) {
            Ok(recognizer) => {
                self.set_recognizer(Some(recognizer));
                self.engine.current = Some(config);
                self.engine.hotwords = None;
                // 止めるエンジンの反映を待たない。
                self.engine.hotwords_turn = Arc::default();
                self.core.set_engine_apply(SettingsApply::Applying);
                self.core.set_engine(EngineAvailability::Preparing)
            }
            Err(reason) => self.engine_failed(config, reason),
        }
    }

    /// 新しい設定のエンジンを使えなかった: 前に動いた設定へ戻す。
    fn engine_failed(&mut self, config: EngineConfig, reason: String) -> Vec<CoreEvent> {
        self.core.set_engine_apply(SettingsApply::Failed {
            reason: reason.clone(),
        });
        // 前に動いた設定へ。まだ動いた設定が無ければ、任意の英語モデルを外した設定へ。
        let fallback = self
            .engine
            .last_good
            .clone()
            .or_else(|| {
                config.english.then(|| EngineConfig {
                    english: false,
                    ..config.clone()
                })
            })
            .filter(|good| *good != config);
        self.engine.failed = Some(config);
        self.engine.current = None;
        let mut events = vec![CoreEvent::Notice {
            level: NoticeLevel::Error,
            code: "engineConfigFailed".into(),
            message: tr!("appActorEngine.engineFailed", reason = reason),
        }];
        if let (Some(good), Some(factory)) = (fallback, self.services.engines.clone()) {
            events.extend(self.replace_engine(factory.as_ref(), good));
            // 戻した設定は動くが、求めた設定は反映できていない。
            self.core.set_engine_apply(SettingsApply::Failed { reason });
        } else {
            self.set_recognizer(None);
            events.extend(self.core.set_engine(EngineAvailability::Failed(reason)));
        }
        events
    }

    /// エンジンの報告（世代の違う古いエンジンのものは捨てる）。
    pub(super) fn engine_delivery(
        &mut self,
        generation: Option<u64>,
        delivery: Delivery,
    ) -> Vec<CoreEvent> {
        let Some(generation) = generation else {
            return self.core.apply_delivery(delivery);
        };
        if generation != self.engine.generation {
            return Vec::new();
        }
        match delivery {
            Delivery::Failed(error) => {
                let config = self.engine.current.clone();
                match config {
                    Some(config) if self.engine.last_good.as_ref() != Some(&config) => {
                        self.engine_failed(config, error.to_string())
                    }
                    _ => self.core.apply_delivery(Delivery::Failed(error)),
                }
            }
            delivery @ Delivery::Ready(_) => {
                self.engine.last_good.clone_from(&self.engine.current);
                if !self.core_engine_apply_failed() {
                    self.core.set_engine_apply(SettingsApply::Applied);
                }
                self.core.apply_delivery(delivery)
            }
            delivery => self.core.apply_delivery(delivery),
        }
    }

    /// 戻した設定で動いている（求めた設定は失敗）か。
    fn core_engine_apply_failed(&self) -> bool {
        self.engine.failed.is_some() && self.engine.failed != self.engine.current
    }

    /// 録音中に辞書へ足した語を、次のエンジンまでホットワードで効かせる。
    fn note_dictionary_delta(&mut self, new_path: Option<&PathBuf>) {
        let running = self
            .engine
            .current
            .as_ref()
            .and_then(|config| config.dictionary.clone());
        // 辞書が空のまま動いているエンジンにも足す（はじめての語が、録音の終わりまで効かないことを防ぐ）。
        if self.engine.current.is_none() || running.as_ref() == new_path {
            if !self.engine.pending_terms.is_empty() {
                self.engine.pending_terms.clear();
                self.engine.pending_from = None;
                self.engine.hotwords = None;
            }
            return;
        }
        if self.engine.pending_from.as_ref() == new_path {
            return;
        }
        let Some(path) = new_path else {
            self.engine.pending_terms.clear();
            self.engine.pending_from = None;
            self.engine.hotwords = None;
            return;
        };
        let old = running.as_deref().map(surface_terms).unwrap_or_default();
        let old: HashSet<String> = old.into_iter().collect();
        let room = crate::settings::MAX_HOTWORDS.saturating_sub(self.core.hotwords().1.len());
        self.engine.pending_terms = surface_terms(path)
            .into_iter()
            .filter(|term| !old.contains(term))
            .take(room)
            .collect();
        self.engine.pending_from = new_path.cloned();
        self.engine.hotwords = None;
    }

    /// 認識経過表示を今の認識器へ伝える（値か認識器が替わったときだけ）。認識の途中でも効く。
    fn apply_partials(&mut self) {
        let wanted = (self.engine.generation, self.core.live_partials());
        if self.engine.partials == Some(wanted) {
            return;
        }
        if let Some(recognizer) = &self.services.recognizer {
            recognizer.set_partials(wanted.1);
            self.engine.partials = Some(wanted);
        }
    }

    /// ホットワードを今の認識器へ反映する（版か認識器が替わったときだけ）。
    fn apply_hotwords(&mut self) {
        let (version, mut terms) = self.core.hotwords();
        for term in &self.engine.pending_terms {
            if terms.len() >= crate::settings::MAX_HOTWORDS {
                break;
            }
            if !terms.iter().any(|have| have == term) {
                terms.push(term.clone());
            }
        }
        let key = (
            self.engine.generation,
            version,
            self.engine.pending_from.clone(),
        );
        if self.engine.hotwords == Some(key.clone()) {
            return;
        }
        self.engine.hotwords = Some(key);
        let Some(recognizer) = self.services.recognizer.clone() else {
            self.core.hotwords_applied(version, Ok(Vec::new()));
            return;
        };
        self.core.set_hotwords_apply(SettingsApply::Applying);
        let sender = self.sender.clone();
        // エンジンの準備を待つあいだに続けて替えると、待っていたスレッドの起きる順は決まっていない。
        let asked = Arc::clone(&self.engine.hotwords_asked);
        let mine = asked.fetch_add(1, Ordering::AcqRel) + 1;
        let turn = Arc::clone(&self.engine.hotwords_turn);
        let spawned = thread::Builder::new()
            .name("asr-hotwords".into())
            .spawn(move || {
                let _turn = turn
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if asked.load(Ordering::Acquire) != mine {
                    return;
                }
                let result = recognizer.set_hotwords(&terms);
                let _ = sender.send(Message::Hotwords(version, result));
            });
        if let Err(e) = spawned {
            self.core
                .hotwords_applied(version, Err(tr!("appActorEngine.applyHotwords", e = e)));
        }
    }

    pub(super) fn hotwords_report(
        &mut self,
        version: u64,
        mut result: Result<Vec<String>, String>,
    ) {
        // 辞書から足した語の不採用は、ホットワード欄の警告に混ぜない。
        if let Ok(rejected) = &mut result {
            let user = self.core.hotwords().1;
            rejected.retain(|term| user.iter().any(|have| have == term));
        }
        self.core.hotwords_applied(version, result);
    }
}

/// 辞書 JSON の見出し語。読めなければ空。
fn surface_terms(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(entries) = serde_json::from_str::<Vec<serde_json::Value>>(&text) else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter_map(|entry| entry.get("term")?.as_str().map(str::to_owned))
        .collect()
}

#[cfg(test)]
mod journal_tests {
    use super::*;

    #[test]
    fn a_dictionary_still_in_use_survives_a_new_one() {
        let dir = std::env::temp_dir().join(format!("app-core-dictionary-{}", std::process::id()));
        let good = write_dictionary(&dir, "[1]", &[]).unwrap();
        let bad = write_dictionary(&dir, "[2]", std::slice::from_ref(&good)).unwrap();
        assert!(good.exists() && bad.exists());
        let next = write_dictionary(&dir, "[3]", std::slice::from_ref(&good)).unwrap();
        assert!(good.exists() && next.exists() && !bad.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
    use asr_adapter::{AsrEvent, EventKind};

    static NEXT_PATH: AtomicU64 = AtomicU64::new(0);

    fn journal_path() -> PathBuf {
        std::env::temp_dir().join(format!(
            "app-core-asr-event-journal-{}-{}",
            std::process::id(),
            NEXT_PATH.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn remove_journal(path: &Path) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(path.with_extension("owner"));
    }

    #[test]
    fn semantic_events_are_rejected_until_the_start_barrier_is_released() {
        let root = journal_path();
        let job = JobId::parse("job0000000000003").unwrap();
        let mut session = ActiveJournal::open(
            &root,
            "project000000003",
            job,
            10,
            5,
            JournalFailureSignal::default(),
        )
        .unwrap();
        let event = AsrEvent::new(EventKind::Final, "must remain gated");
        assert!(session.record_delivery(Delivery::Event(event)).is_none());
        assert_eq!(session.journal.last_sequence(), 0);
        drop(session);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn stale_engine_generation_cannot_bypass_an_active_journal() {
        let root = journal_path();
        let job = JobId::parse("job0000000000004").unwrap();
        let mut session = ActiveJournal::open(
            &root,
            "project000000004",
            job,
            12,
            6,
            JournalFailureSignal::default(),
        )
        .unwrap();
        session.signal.accept_events.store(true, Ordering::Release);
        let event = Delivery::Event(AsrEvent::new(EventKind::Final, "stale generation"));
        assert!(route_semantic_delivery(Some(&mut session), 5, event).is_none());
        assert_eq!(session.journal.last_sequence(), 0);
        drop(session);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn semantic_event_without_active_journal_remains_available_for_non_journal_paths() {
        let event = Delivery::Event(AsrEvent::new(EventKind::Final, "rerecognition"));
        let routed = route_semantic_delivery(None, 5, event);
        assert!(matches!(routed, Some((Delivery::Event(_), None))));
    }

    #[test]
    fn semantic_event_is_synced_before_it_is_returned_for_actor_delivery() {
        let root = journal_path();
        let job = JobId::parse("job0000000000001").unwrap();
        let mut session = ActiveJournal::open(
            &root,
            "project000000001",
            job,
            7,
            3,
            JournalFailureSignal::default(),
        )
        .unwrap();
        let path = session.journal.path().to_path_buf();
        session.signal.accept_events.store(true, Ordering::Release);
        let owner = JournalOwner::new("project000000001", job.to_string(), 7).unwrap();
        let event = AsrEvent::new(EventKind::Final, "durable final");

        let delivery = session.record_delivery(Delivery::Event(event.clone()));
        let Some((Delivery::Event(_), Some(receipt))) = delivery else {
            panic!("durable semantic events must carry a journal receipt");
        };
        assert_eq!(receipt.journal_id, session.journal_id);
        assert_eq!(receipt.job, job);
        assert_eq!(receipt.generation, 7);
        assert_eq!(receipt.sequence, 1);
        drop(session);

        let mut journal = DurableEventJournal::open_owned(&path, &owner).unwrap();
        let record = journal.next_record().unwrap().unwrap();
        assert_eq!(record.sequence, 1);
        assert_eq!(record.generation, 7);
        assert_eq!(record.event.as_ref().unwrap().text, event.text);
        assert!(!record.terminal);
        assert!(journal.next_record().unwrap().is_none());
        drop(journal);
        remove_journal(&path);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn semantic_callbacks_are_rejected_after_durable_terminal_boundary() {
        let root = journal_path();
        let job = JobId::parse("job0000000000005").unwrap();
        let signal = JournalFailureSignal::default();
        let mut session =
            ActiveJournal::open(&root, "project000000005", job, 13, 7, signal.clone()).unwrap();
        let path = session.journal.path().to_path_buf();
        let owner = JournalOwner::new("project000000005", job.to_string(), 13).unwrap();

        signal.accept_events.store(true, Ordering::Release);
        let first = session.record_delivery(Delivery::Event(AsrEvent::new(
            EventKind::Final,
            "before terminal",
        )));
        assert!(matches!(
            first,
            Some((Delivery::Event(_), Some(JournalReceipt { sequence: 1, .. })))
        ));

        // This is the barrier used before Actor drains the journal. A callback racing
        // with the drain must be rejected before the terminal record is appended.
        session.stop_accepting_events();
        assert!(!signal.accept_events.load(Ordering::Acquire));
        let late = session.record_delivery(Delivery::Event(AsrEvent::new(
            EventKind::Final,
            "late callback must be dropped",
        )));
        assert!(late.is_none());
        assert_eq!(session.journal.last_sequence(), 1);

        let terminal_sequence = session.append_terminal().unwrap();
        assert_eq!(terminal_sequence, 2);
        assert_eq!(session.journal.last_sequence(), terminal_sequence);
        assert_eq!(session.journal.terminal_sequence(), Some(terminal_sequence));

        drop(session);
        let mut reopened = DurableEventJournal::open_owned(&path, &owner).unwrap();
        let event = reopened.next_record().unwrap().unwrap();
        assert_eq!(event.sequence, 1);
        assert_eq!(event.event.unwrap().text, "before terminal");
        let terminal = reopened.next_record().unwrap().unwrap();
        assert!(terminal.terminal);
        assert_eq!(terminal.sequence, terminal_sequence);
        assert!(reopened.next_record().unwrap().is_none());

        drop(reopened);
        remove_journal(&path);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn journal_write_failure_becomes_an_explicit_failed_delivery() {
        let root = journal_path();
        let job = JobId::parse("job0000000000002").unwrap();
        let signal = JournalFailureSignal::default();
        let mut session =
            ActiveJournal::open(&root, "project000000002", job, 9, 4, signal.clone()).unwrap();

        signal.accept_events.store(true, Ordering::Release);
        let delivery = session.record_delivery(Delivery::Event(AsrEvent::new(
            EventKind::Partial,
            "must not enter the durable journal",
        )));
        assert!(matches!(
            delivery,
            Some((Delivery::Failed(AsrError::Load(_)), None))
        ));
        assert!(signal.failed.load(Ordering::Acquire));
        assert!(signal.stop.load(Ordering::Acquire));
        assert!(signal.finalize_on_stop.load(Ordering::Acquire));
        let subsequent = session.record_delivery(Delivery::Event(AsrEvent::new(
            EventKind::Final,
            "must fail closed after a journal write failure",
        )));
        assert!(subsequent.is_none());
        assert_eq!(session.journal.last_sequence(), 0);
        drop(session);
        let path = root
            .join("events")
            .join(format!("project000000002-{job}-{:016x}.journal", 9));
        remove_journal(&path);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn partial_delivery_is_not_written_to_the_durable_journal() {
        let root = journal_path();
        let job = JobId::parse("job0000000000003").unwrap();
        let mut session = ActiveJournal::open(
            &root,
            "project000000003",
            job,
            11,
            5,
            JournalFailureSignal::default(),
        )
        .unwrap();
        let path = session.journal.path().to_path_buf();

        let delivery = session.record_delivery(Delivery::Partial(AsrEvent::new(
            EventKind::Partial,
            "coalesced",
        )));
        assert!(matches!(delivery, Some((Delivery::Partial(_), None))));
        assert_eq!(session.journal.last_sequence(), 0);
        drop(session);
        remove_journal(&path);
        let _ = std::fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod terminal_append_failure_tests {
    use super::*;
    use asr_adapter::AsrEvent;
    use std::sync::atomic::AtomicU64;

    static NEXT_PATH: AtomicU64 = AtomicU64::new(0);

    fn root() -> PathBuf {
        std::env::temp_dir().join(format!(
            "app-core-terminal-failure-{}-{}",
            std::process::id(),
            NEXT_PATH.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn failed_journal_cannot_be_promoted_to_a_terminal_boundary() {
        let root = root();
        let job = JobId::parse("job0000000000006").unwrap();
        let signal = JournalFailureSignal::default();
        let mut session =
            ActiveJournal::open(&root, "project000000006", job, 17, 9, signal.clone()).unwrap();
        signal.accept_events.store(true, Ordering::Release);
        let accepted = session.record_delivery(Delivery::Event(AsrEvent::new(
            asr_adapter::EventKind::Final,
            "durable-before-failure",
        )));
        assert!(matches!(
            accepted,
            Some((Delivery::Event(_), Some(JournalReceipt { sequence: 1, .. })))
        ));

        // A prior durable-write failure must fail closed. In particular, the Actor
        // must not write a Cancelled/Completed binding for an unconfirmed journal.
        signal.failed.store(true, Ordering::Release);
        let before = session.journal.last_sequence();
        assert!(session.append_terminal().is_err());
        assert_eq!(session.journal.last_sequence(), before);
        assert_eq!(session.journal.terminal_sequence(), None);

        drop(session);
        let _ = std::fs::remove_dir_all(root);
    }
}
