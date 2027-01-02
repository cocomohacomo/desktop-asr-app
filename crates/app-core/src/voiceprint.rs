//! 声紋（APP-12, 基本仕様 16.19.5・16.37.3）の状態と判断。
//!
//! 声紋の正本は ASR ライブラリの暗号化声紋ストア。アプリは 1 人ずつ登録・名前の変更・
//! 使う/使わない・削除を指示し、一覧を写して見せるだけ（アプリ DB・.vdoc に声紋本体を持たない）。
//!
//! - ストアの呼び出しはロック待ち（別のプログラムが書いている間、最大 10 秒）や話者モデルの
//!   読み込みで止まるので、アクターの専用スレッドで 1 つずつ行う。前の操作が終わるまで次は
//!   受け付けない（`VoiceprintBusy`）。
//! - 別のプログラムが同時に書いて 10 秒待っても書けなければ、何も変えずに知らせる（`voiceprintBusy`）。
//! - 開けないストア（別のユーザー・PC、鍵が無い、改ざん）は読み取り専用の扱いにし、上書きしない。
//! - 暗号化できない環境では機能ごと使えない（平文へ退避しない）。
//! - 文書の Undo の対象ではない（ストアの登録は Undo で消えない）。

use contract::{
    CommandResult, CoreEvent, NoticeLevel, RejectCode, SamplePos, VoiceprintLibraryView,
    VoiceprintProfileView, VoiceprintStoreState,
};
use messages::tr;

use std::sync::Arc;

use contract::VoiceprintBackupKind;

use crate::core::Core;
use crate::recognition::Recognizer;
use crate::voiceprint_backup::{
    MIN_PASSPHRASE_CHARS, Passphrase, RestoreSource, VoiceprintBackupInfo, VoiceprintBackups,
    put_back, replace_store,
};

/// 登録に使う音声の長さの範囲（秒）。ライブラリは無音を除いて 3 秒ごとに 1 サンプルを作る。
pub const ENROLL_SECONDS: std::ops::RangeInclusive<f64> = 3.0..=120.0;

/// 声紋ストアの失敗の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceprintErrorKind {
    /// 別のプログラムが書き込み中（待っても終わらなかった）。何も書いていない。
    Busy,
    /// ストアを開けない（上書きしない）。
    AccessDenied,
    /// 登録済みの声紋が別の話者モデルで作られている（比べられないので、足せない）。
    OtherModel,
    /// その人が居ない。
    NotFound,
    /// 登録に使う話者モデルが無い。
    NotReady,
    /// 登録に使う音声の品質が足りない（短い・雑音・音割れ）。何も書いていない。
    Quality,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceprintError {
    pub kind: VoiceprintErrorKind,
    pub message: String,
}

impl VoiceprintError {
    pub fn new(kind: VoiceprintErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// 声紋ストア（実体は `asr_adapter::VoiceprintStore`）。呼び出しは止まることがある。
pub trait Voiceprints: Send {
    /// 使えるか（開けないストアなら `AccessDenied`）。
    fn status(&mut self) -> Result<(), VoiceprintError>;
    fn list(&mut self) -> Result<Vec<VoiceprintProfileView>, VoiceprintError>;
    /// mono の PCM から登録する。戻り値は追加したサンプル数（0 なら声が足りなかった）。
    fn enroll(
        &mut self,
        samples: &[f32],
        sample_rate: u32,
        id: &str,
        name: &str,
    ) -> Result<usize, VoiceprintError>;
    fn rename(&mut self, id: &str, name: &str) -> Result<(), VoiceprintError>;
    fn set_active(&mut self, id: &str, active: bool) -> Result<(), VoiceprintError>;
    fn delete(&mut self, id: &str) -> Result<(), VoiceprintError>;
    /// ストアのファイル（バックアップの元）。
    fn store_file(&mut self) -> Option<std::path::PathBuf> {
        None
    }
    /// ファイルを読み直す（バックアップから戻した後）。
    fn reload(&mut self) -> Result<(), VoiceprintError> {
        Ok(())
    }
}

/// ライブラリの説明が「別の話者モデルで作った声紋」を指すか（ライブラリの `VOICEPRINT_DB.md` §7。
/// 専用の番号は無く、開けないストアと同じ番号で返る）。
pub(crate) fn made_with_another_model(message: &str) -> bool {
    message.contains("another speaker model")
}

/// 準備の警告から、別の話者モデルの声紋についてのものを抜く。あったら真。
/// 説明は「;」を含み、2 つの警告に分かれて届く。
pub(crate) fn take_other_model(warnings: &mut Vec<String>) -> bool {
    let before = warnings.len();
    warnings.retain(|w| !made_with_another_model(w));
    let found = warnings.len() < before;
    if found {
        warnings.retain(|w| !w.starts_with("enroll again with this one"));
    }
    found
}

fn adapter_error(error: &asr_adapter::AsrError) -> VoiceprintError {
    use asr_adapter::sys;
    let kind = match error.code() {
        Some(sys::ERR_BUSY) => VoiceprintErrorKind::Busy,
        Some(sys::ERR_ACCESS_DENIED) if made_with_another_model(&error.to_string()) => {
            VoiceprintErrorKind::OtherModel
        }
        Some(sys::ERR_ACCESS_DENIED | sys::ERR_PASSPHRASE_REQUIRED) => {
            VoiceprintErrorKind::AccessDenied
        }
        Some(sys::ERR_NOT_FOUND) => VoiceprintErrorKind::NotFound,
        Some(sys::ERR_NOT_READY) => VoiceprintErrorKind::NotReady,
        _ => VoiceprintErrorKind::Other,
    };
    VoiceprintError::new(kind, error.to_string())
}

impl Voiceprints for asr_adapter::VoiceprintStore {
    fn status(&mut self) -> Result<(), VoiceprintError> {
        asr_adapter::VoiceprintStore::status(self).map_err(|e| adapter_error(&e))
    }

    fn list(&mut self) -> Result<Vec<VoiceprintProfileView>, VoiceprintError> {
        asr_adapter::VoiceprintStore::list(self)
            .map(|profiles| {
                profiles
                    .into_iter()
                    .map(|p| VoiceprintProfileView {
                        id: p.id,
                        display_name: p.name,
                        samples: p.samples,
                        seconds: p.seconds,
                        active: p.active,
                    })
                    .collect()
            })
            .map_err(|e| adapter_error(&e))
    }

    fn enroll(
        &mut self,
        samples: &[f32],
        sample_rate: u32,
        id: &str,
        name: &str,
    ) -> Result<usize, VoiceprintError> {
        asr_adapter::VoiceprintStore::enroll(self, samples, sample_rate, id, Some(name))
            .map_err(|e| adapter_error(&e))
    }

    fn rename(&mut self, id: &str, name: &str) -> Result<(), VoiceprintError> {
        asr_adapter::VoiceprintStore::rename(self, id, name).map_err(|e| adapter_error(&e))
    }

    fn set_active(&mut self, id: &str, active: bool) -> Result<(), VoiceprintError> {
        asr_adapter::VoiceprintStore::set_active(self, id, active).map_err(|e| adapter_error(&e))
    }

    fn delete(&mut self, id: &str) -> Result<(), VoiceprintError> {
        asr_adapter::VoiceprintStore::delete(self, id).map_err(|e| adapter_error(&e))
    }

    fn store_file(&mut self) -> Option<std::path::PathBuf> {
        asr_adapter::VoiceprintStore::path(self).ok()
    }

    fn reload(&mut self) -> Result<(), VoiceprintError> {
        asr_adapter::VoiceprintStore::reload(self).map_err(|e| adapter_error(&e))
    }
}

/// アクターへ渡す声紋ストア。
pub enum VoiceprintService {
    Store(Box<dyn Voiceprints>),
    /// 使えない理由（ライブラリが無い、暗号化できない環境）。
    Unavailable(String),
}

impl Default for VoiceprintService {
    fn default() -> Self {
        Self::Unavailable(tr!("appVoiceprint.default").into())
    }
}

impl std::fmt::Debug for VoiceprintService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(_) => f.write_str("Store"),
            Self::Unavailable(reason) => f.debug_tuple("Unavailable").field(reason).finish(),
        }
    }
}

/// 専用スレッドで行う声紋ストアの操作。
#[derive(Debug, Clone, PartialEq)]
pub enum VoiceprintOp {
    Refresh,
    /// 音声ファイルの `[start, end)`（元の音声のフレーム）を mono にして登録する。
    Enroll {
        source: audio::AudioSource,
        start: u64,
        end: u64,
        id: String,
        name: String,
    },
    Rename {
        id: String,
        name: String,
    },
    SetActive {
        id: String,
        active: bool,
    },
    Delete {
        id: String,
    },
    /// バックアップを作る（パスフレーズが無ければ端末用）。
    Backup {
        passphrase: Option<Passphrase>,
    },
    /// バックアップから戻す。
    Restore {
        source: RestoreSource,
        passphrase: Option<Passphrase>,
    },
}

/// 操作の結果（操作の後に読み直した一覧を含む）。
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceprintDone {
    pub op: VoiceprintOp,
    /// 変更の結果（登録なら追加したサンプル数）。
    pub outcome: Result<usize, VoiceprintError>,
    pub status: Result<(), VoiceprintError>,
    pub profiles: Result<Vec<VoiceprintProfileView>, VoiceprintError>,
    /// 変更の後の自動バックアップの失敗。
    pub auto_backup: Option<String>,
    /// バックアップの一覧（置き場が無ければ `None`）。
    pub backups: Option<Vec<VoiceprintBackupInfo>>,
}

impl VoiceprintDone {
    /// 変更がストアに書かれたか（エンジンに読み直させる）。
    pub fn changed(&self) -> bool {
        match (&self.op, &self.outcome) {
            (VoiceprintOp::Refresh | VoiceprintOp::Backup { .. }, _) | (_, Err(_)) => false,
            (VoiceprintOp::Enroll { .. }, Ok(added)) => *added > 0,
            _ => true,
        }
    }
}

/// 声紋スレッドが使う部品（バックアップの置き場と、パスフレーズの封印に使う認識器）。
#[derive(Default)]
pub struct OpContext {
    pub backups: Option<VoiceprintBackups>,
    pub recognizer: Option<Arc<dyn Recognizer>>,
}

fn other(message: impl Into<String>) -> VoiceprintError {
    VoiceprintError::new(VoiceprintErrorKind::Other, message)
}

/// 声紋ストアを操作して一覧を読み直す（アクターの声紋スレッドで呼ぶ）。
pub fn run_op(store: &mut dyn Voiceprints, op: VoiceprintOp, ctx: &OpContext) -> VoiceprintDone {
    let outcome = match &op {
        VoiceprintOp::Refresh => Ok(0),
        VoiceprintOp::Enroll {
            source,
            start,
            end,
            id,
            name,
        } => read_mono(source, *start, *end).and_then(|(pcm, rate)| {
            let problems = crate::enroll_quality::assess(&pcm, rate).problems();
            if problems.is_empty() {
                store.enroll(&pcm, rate, id, name)
            } else {
                Err(VoiceprintError::new(
                    VoiceprintErrorKind::Quality,
                    problems.join("。"),
                ))
            }
        }),
        VoiceprintOp::Rename { id, name } => store.rename(id, name).map(|()| 0),
        VoiceprintOp::SetActive { id, active } => store.set_active(id, *active).map(|()| 0),
        VoiceprintOp::Delete { id } => store.delete(id).map(|()| 0),
        VoiceprintOp::Backup { passphrase } => backup(store, passphrase.as_ref(), ctx),
        VoiceprintOp::Restore { source, passphrase } => {
            restore(store, source, passphrase.as_ref(), ctx)
        }
    };
    let status = store.status();
    let profiles = store.list();
    // 変更の後（と読み込み時）に端末用の世代を作る（前の世代と同じなら作らない）。
    let wants_backup = match (&op, &outcome) {
        (VoiceprintOp::Refresh, _) => status.is_ok(),
        (VoiceprintOp::Backup { .. } | VoiceprintOp::Restore { .. }, _) | (_, Err(_)) => false,
        (VoiceprintOp::Enroll { .. }, Ok(added)) => *added > 0,
        _ => true,
    };
    let auto_backup = match (&ctx.backups, wants_backup) {
        (Some(backups), true) => {
            let count = profiles.as_ref().map_or(0, Vec::len);
            store
                .store_file()
                .and_then(|file| backups.backup_store(&file, count).err())
        }
        _ => None,
    };
    VoiceprintDone {
        op,
        outcome,
        status,
        profiles,
        auto_backup,
        backups: ctx.backups.as_ref().map(VoiceprintBackups::list),
    }
}

fn backup(
    store: &mut dyn Voiceprints,
    passphrase: Option<&Passphrase>,
    ctx: &OpContext,
) -> Result<usize, VoiceprintError> {
    let backups = ctx
        .backups
        .as_ref()
        .ok_or_else(|| other(tr!("appVoiceprint.backup")))?;
    let count = store.list()?.len();
    match passphrase {
        None => {
            let file = store
                .store_file()
                .ok_or_else(|| other(tr!("appVoiceprint.backup2")))?;
            backups
                .backup_store(&file, count)
                .map(|made| usize::from(made.is_some()))
                .map_err(other)
        }
        Some(passphrase) => {
            let recognizer = ctx
                .recognizer
                .as_ref()
                .ok_or_else(|| other(tr!("appVoiceprint.backup3")))?;
            backups
                .backup_with_passphrase(count, |path| {
                    recognizer.export_voiceprints(path, &passphrase.0)
                })
                .map(|_| 1)
                .map_err(other)
        }
    }
}

fn restore(
    store: &mut dyn Voiceprints,
    source: &RestoreSource,
    passphrase: Option<&Passphrase>,
    ctx: &OpContext,
) -> Result<usize, VoiceprintError> {
    let backups = ctx
        .backups
        .as_ref()
        .ok_or_else(|| other(tr!("appVoiceprint.backup")))?;
    let (path, kind) = backups.source(source).map_err(other)?;
    let file = store
        .store_file()
        .ok_or_else(|| other(tr!("appVoiceprint.backup2")))?;
    match kind {
        VoiceprintBackupKind::Device => {
            let aside = backups.set_aside(&file).map_err(other)?;
            replace_store(&file, &path).map_err(other)?;
            let opened = store.reload().and_then(|()| store.status());
            if let Err(e) = opened {
                // 鍵が合わない（別の PC・利用者の世代）: 元のストアへ戻す。
                return_store(store, &file, aside.as_deref())?;
                return Err(VoiceprintError::new(e.kind, tr!("appVoiceprint.restore")));
            }
            Ok(0)
        }
        VoiceprintBackupKind::Passphrase => {
            let passphrase = passphrase.ok_or_else(|| other(tr!("appVoiceprint.restore2")))?;
            let recognizer = ctx
                .recognizer
                .as_ref()
                .ok_or_else(|| other(tr!("appVoiceprint.restore3")))?;
            let aside = backups.set_aside(&file).map_err(other)?;
            if let Err(e) = recognizer.import_voiceprints(&path, &passphrase.0) {
                // 途中まで書き換えて失敗することもある。
                return_store(store, &file, aside.as_deref())?;
                return Err(other(tr!("appVoiceprint.restore4", e = e)));
            }
            let _ = store.reload();
            Ok(0)
        }
    }
}

/// 退避したストアへ戻して開き直す。戻せなければ、退避した場所を知らせる。
fn return_store(
    store: &mut dyn Voiceprints,
    file: &std::path::Path,
    aside: Option<&std::path::Path>,
) -> Result<(), VoiceprintError> {
    let returned = put_back(file, aside);
    let _ = store.reload();
    returned.map_err(|e| {
        let aside = aside.unwrap_or(file).display();
        other(tr!("appVoiceprint.returnStore", e = e, aside = aside))
    })
}

/// 音声の範囲を mono で読む（元のサンプルレートのまま。ライブラリが 16 kHz へ変換する）。
fn read_mono(
    source: &audio::AudioSource,
    start: u64,
    end: u64,
) -> Result<(Vec<f32>, u32), VoiceprintError> {
    let failed = |e: audio::AudioError| {
        VoiceprintError::new(
            VoiceprintErrorKind::Other,
            tr!("appVoiceprint.readMono", e = e),
        )
    };
    let mut reader = audio::open_source(source).map_err(failed)?;
    let channels = usize::from(reader.channels()).max(1);
    let (mut position, mut raw) = (start, Vec::new());
    let mut mono = Vec::with_capacity(usize::try_from(end - start).unwrap_or(0));
    let mut mixer = PhaseMixer::new(channels);
    while position < end {
        raw.clear();
        let want = usize::try_from(end - position)
            .unwrap_or(usize::MAX)
            .min(65_536);
        let n = reader.read_at(position, want, &mut raw).map_err(failed)?;
        if n == 0 {
            break;
        }
        mixer.add(&raw, &mut mono);
        position += n as u64;
    }
    Ok((mono, reader.sample_rate()))
}

/// 多チャンネルを平均して mono にする。チャンネル 0 と逆につながったチャンネルは符号を返してから足す
/// （そのまま平均すると声が打ち消し合い、登録できない）。見分け方はライブラリの `input_mode=mix` と同じで、
/// 波形と、その 1 サンプルごとの差の、両方の相関を見る（離れたマイクの低い声だけの逆相と区別する）。
struct PhaseMixer {
    channels: Vec<PhaseSums>,
}

#[derive(Clone, Copy, Default)]
struct PhaseSums {
    last: f32,
    energy: f64,
    product: f64,
    step_energy: f64,
    step_product: f64,
}

impl PhaseMixer {
    fn new(channels: usize) -> Self {
        Self {
            channels: vec![PhaseSums::default(); channels.max(1)],
        }
    }

    /// インターリーブの続きを足す。逆かどうかは、これまでの全部で決める。
    #[allow(clippy::cast_precision_loss)] // チャンネル数は小さい
    fn add(&mut self, interleaved: &[f32], mono: &mut Vec<f32>) {
        let channels = self.channels.len();
        for frame in interleaved.chunks_exact(channels) {
            let first = frame[0];
            let step = f64::from(first - self.channels[0].last);
            for (sums, &sample) in self.channels.iter_mut().zip(frame) {
                let own = f64::from(sample - sums.last);
                sums.energy += f64::from(sample) * f64::from(sample);
                sums.product += f64::from(first) * f64::from(sample);
                sums.step_energy += own * own;
                sums.step_product += step * own;
                sums.last = sample;
            }
        }
        let first = self.channels[0];
        let gains: Vec<f32> = self
            .channels
            .iter()
            .map(|c| {
                let inverted = c.product < -0.8 * (first.energy * c.energy).sqrt()
                    && c.step_product < -0.6 * (first.step_energy * c.step_energy).sqrt();
                if inverted { -1.0 } else { 1.0 }
            })
            .collect();
        mono.extend(interleaved.chunks_exact(channels).map(|frame| {
            let sum: f32 = frame.iter().zip(&gains).map(|(s, gain)| s * gain).sum();
            sum / channels as f32
        }));
    }
}

/// 声紋の状態（Core が持つ。一覧はストアの写し）。
#[derive(Debug, Clone)]
pub struct VoiceprintState {
    pub store: VoiceprintStoreState,
    pub profiles: Vec<VoiceprintProfileView>,
    pub working: bool,
    pub backups: Vec<VoiceprintBackupInfo>,
}

impl Default for VoiceprintState {
    fn default() -> Self {
        Self {
            store: VoiceprintStoreState::Unavailable {
                reason: tr!("appVoiceprint.default").into(),
            },
            profiles: Vec::new(),
            working: false,
            backups: Vec::new(),
        }
    }
}

type Outcome = Result<(VoiceprintOp, Vec<CoreEvent>), CommandResult>;

fn reject(code: RejectCode, message: impl Into<String>) -> Outcome {
    Err(CommandResult::rejected(code, message))
}

fn notice(level: NoticeLevel, code: &str, message: impl Into<String>) -> CoreEvent {
    CoreEvent::Notice {
        level,
        code: code.into(),
        message: message.into(),
    }
}

impl Core {
    pub fn voiceprint_view(&self) -> VoiceprintLibraryView {
        VoiceprintLibraryView {
            state: self.voiceprints.store.clone(),
            profiles: self.voiceprints.profiles.clone(),
            working: self.voiceprints.working,
            backups: self
                .voiceprints
                .backups
                .iter()
                .map(VoiceprintBackupInfo::view)
                .collect(),
        }
    }

    pub(crate) fn voiceprint_event(&self) -> CoreEvent {
        CoreEvent::VoiceprintsChanged {
            voiceprints: self.voiceprint_view(),
        }
    }

    /// 声紋ストアが取り付けられた（`None` は使えない理由付き）。読み込みはこの後に行う。
    pub fn voiceprints_attached(&mut self, unavailable: Option<String>) -> Vec<CoreEvent> {
        self.voiceprints = match unavailable {
            Some(reason) => VoiceprintState {
                store: VoiceprintStoreState::Unavailable { reason },
                ..VoiceprintState::default()
            },
            None => VoiceprintState {
                store: VoiceprintStoreState::Loading,
                profiles: Vec::new(),
                working: true,
                backups: Vec::new(),
            },
        };
        vec![self.voiceprint_event()]
    }

    fn profile(&self, id: &str) -> Option<&VoiceprintProfileView> {
        self.voiceprints.profiles.iter().find(|p| p.id == id)
    }

    /// 変更を受け付けられるか（読み込み・前の操作の途中は受けない）。
    fn voiceprint_ready(&self, change: bool) -> Result<(), CommandResult> {
        let rejected = |code, message: &str| Err(CommandResult::rejected(code, message));
        match &self.voiceprints.store {
            VoiceprintStoreState::Unavailable { reason } => {
                return rejected(RejectCode::FeatureUnavailable, reason);
            }
            VoiceprintStoreState::AccessDenied { reason } if change => {
                return rejected(RejectCode::FeatureUnavailable, reason);
            }
            _ => {}
        }
        if self.voiceprints.working {
            return rejected(
                RejectCode::VoiceprintBusy,
                tr!("appVoiceprint.voiceprintReady"),
            );
        }
        Ok(())
    }

    fn start_voiceprint_op(&mut self, op: VoiceprintOp) -> (VoiceprintOp, Vec<CoreEvent>) {
        self.voiceprints.working = true;
        (op, vec![self.voiceprint_event()])
    }

    pub fn refresh_voiceprints(&mut self) -> Outcome {
        self.voiceprint_ready(false)?;
        Ok(self.start_voiceprint_op(VoiceprintOp::Refresh))
    }

    /// 文書の音声の範囲から登録する。
    pub fn enroll_voiceprint(
        &mut self,
        profile_id: Option<&str>,
        display_name: &str,
        from: SamplePos,
        to: SamplePos,
    ) -> Outcome {
        self.voiceprint_ready(true)?;
        let name = display_name.trim();
        if name.is_empty() {
            return reject(
                RejectCode::InvariantViolation,
                tr!("appVoiceprint.enrollVoiceprint"),
            );
        }
        if self.recording.is_some() {
            return reject(RejectCode::Locked, tr!("appVoiceprint.enrollVoiceprint2"));
        }
        let Some(audio) = &self.recognition.audio else {
            return reject(
                RejectCode::FeatureUnavailable,
                tr!("appVoiceprint.enrollVoiceprint3"),
            );
        };
        let (source, rate, frames) = (audio.source.clone(), audio.sample_rate, audio.frames);
        let (start, end) = (from.0, to.0.min(frames));
        if start >= end {
            return reject(
                RejectCode::NoValidTime,
                tr!("appVoiceprint.enrollVoiceprint4"),
            );
        }
        #[allow(clippy::cast_precision_loss)] // 2^52 フレームを超える音声は無い
        let seconds = (end - start) as f64 / f64::from(rate.max(1));
        if seconds < *ENROLL_SECONDS.start() {
            return reject(
                RejectCode::NoValidTime,
                tr!(
                    "appVoiceprint.enrollVoiceprint5",
                    start = format_args!("{:.0}", ENROLL_SECONDS.start()),
                    seconds = format_args!("{:.1}", seconds)
                ),
            );
        }
        if seconds > *ENROLL_SECONDS.end() {
            return reject(
                RejectCode::InvariantViolation,
                tr!(
                    "appVoiceprint.enrollVoiceprint6",
                    end = format_args!("{:.0}", ENROLL_SECONDS.end())
                ),
            );
        }
        let id = match profile_id {
            Some(id) if self.profile(id).is_none() => {
                return reject(
                    RejectCode::UnknownVoiceprint,
                    tr!("appVoiceprint.enrollVoiceprint7"),
                );
            }
            Some(id) => id.to_owned(),
            None => {
                let profiles = &self.voiceprints.profiles;
                let taken = |id: domain::Id16| profiles.iter().any(|p| p.id == id.to_string());
                self.ids.new_id(&taken).to_string()
            }
        };
        Ok(self.start_voiceprint_op(VoiceprintOp::Enroll {
            source,
            start,
            end,
            id,
            name: name.to_owned(),
        }))
    }

    pub fn rename_voiceprint(&mut self, id: &str, display_name: &str) -> Outcome {
        self.voiceprint_ready(true)?;
        let name = display_name.trim();
        if name.is_empty() {
            return reject(
                RejectCode::InvariantViolation,
                tr!("appVoiceprint.enrollVoiceprint"),
            );
        }
        self.known_profile(id)?;
        Ok(self.start_voiceprint_op(VoiceprintOp::Rename {
            id: id.to_owned(),
            name: name.to_owned(),
        }))
    }

    pub fn set_voiceprint_active(&mut self, id: &str, active: bool) -> Outcome {
        self.voiceprint_ready(true)?;
        self.known_profile(id)?;
        Ok(self.start_voiceprint_op(VoiceprintOp::SetActive {
            id: id.to_owned(),
            active,
        }))
    }

    pub fn delete_voiceprint(&mut self, id: &str) -> Outcome {
        self.voiceprint_ready(true)?;
        self.known_profile(id)?;
        Ok(self.start_voiceprint_op(VoiceprintOp::Delete { id: id.to_owned() }))
    }

    /// `BackupVoiceprints`。
    pub fn backup_voiceprints(&mut self, passphrase: Option<&str>) -> Outcome {
        self.voiceprint_ready(true)?;
        let passphrase = match passphrase {
            Some(p) => Some(self.passphrase_for_engine(p)?),
            None => None,
        };
        Ok(self.start_voiceprint_op(VoiceprintOp::Backup { passphrase }))
    }

    /// `RestoreVoiceprints`。開けないストア（鍵が合わない・壊れた）からも戻せる。
    pub fn restore_voiceprints(
        &mut self,
        backup_id: Option<&str>,
        path: Option<&str>,
        passphrase: Option<&str>,
    ) -> Outcome {
        self.voiceprint_ready(false)?;
        if self.recording.is_some() || self.current_job().is_some() {
            return reject(RejectCode::Locked, tr!("appVoiceprint.restoreVoiceprints"));
        }
        let (source, kind) = match (backup_id, path) {
            (Some(id), None) => {
                let Some(info) = self.voiceprints.backups.iter().find(|b| b.id == id) else {
                    return reject(
                        RejectCode::UnknownItem,
                        tr!("appVoiceprint.restoreVoiceprints2"),
                    );
                };
                (RestoreSource::Backup(id.to_owned()), info.kind)
            }
            (None, Some(path)) => (
                RestoreSource::File(path.into()),
                VoiceprintBackupKind::Passphrase,
            ),
            _ => {
                return reject(
                    RejectCode::InvalidSetting,
                    tr!("appVoiceprint.restoreVoiceprints3"),
                );
            }
        };
        let passphrase = match (kind, passphrase) {
            (VoiceprintBackupKind::Passphrase, Some(p)) => Some(self.passphrase_for_engine(p)?),
            (VoiceprintBackupKind::Passphrase, None) => {
                return reject(
                    RejectCode::InvalidSetting,
                    tr!("appVoiceprint.restoreVoiceprints4"),
                );
            }
            (VoiceprintBackupKind::Device, _) => None,
        };
        Ok(self.start_voiceprint_op(VoiceprintOp::Restore { source, passphrase }))
    }

    /// パスフレーズの規則と、封印に使うエンジン（話者識別が有効で準備済み）を確かめる。
    fn passphrase_for_engine(&self, passphrase: &str) -> Result<Passphrase, CommandResult> {
        let rejected = |code, message: String| Err(CommandResult::rejected(code, message));
        if passphrase.chars().count() < MIN_PASSPHRASE_CHARS {
            return rejected(
                RejectCode::InvalidSetting,
                tr!(
                    "appVoiceprint.passphraseForEngine",
                    min_passphrase_chars = MIN_PASSPHRASE_CHARS
                ),
            );
        }
        if passphrase.chars().any(char::is_control) {
            return rejected(
                RejectCode::InvalidSetting,
                tr!("appVoiceprint.passphraseForEngine2").into(),
            );
        }
        if !matches!(
            self.recognition.engine,
            crate::recognition::EngineAvailability::Ready
        ) || !self.wanted_engine().2
        {
            return rejected(
                RejectCode::FeatureUnavailable,
                tr!("appVoiceprint.passphraseForEngine3").into(),
            );
        }
        Ok(Passphrase(passphrase.to_owned()))
    }

    fn known_profile(&self, id: &str) -> Result<(), CommandResult> {
        if self.profile(id).is_some() {
            Ok(())
        } else {
            Err(CommandResult::rejected(
                RejectCode::UnknownVoiceprint,
                tr!("appVoiceprint.enrollVoiceprint7"),
            ))
        }
    }

    /// 声紋スレッドの操作が終わった。
    pub fn voiceprint_finished(&mut self, done: &VoiceprintDone) -> Vec<CoreEvent> {
        let mut events = Vec::new();
        self.voiceprints.working = false;
        self.voiceprints.store = match &done.status {
            Ok(()) => VoiceprintStoreState::Ready,
            Err(e) if e.kind == VoiceprintErrorKind::AccessDenied => {
                VoiceprintStoreState::AccessDenied {
                    reason: tr!("appVoiceprint.voiceprintFinished").into(),
                }
            }
            Err(e) => VoiceprintStoreState::Unavailable {
                reason: tr!("appVoiceprint.voiceprintFinished2", message = e.message),
            },
        };
        match &done.profiles {
            Ok(profiles) => {
                self.voiceprints.profiles.clone_from(profiles);
                // 既知話者の名前・有無の表示が変わる。
                self.settings_changed();
            }
            Err(e) if done.status.is_ok() => events.push(notice(
                NoticeLevel::Error,
                "voiceprintReadFailed",
                tr!("appVoiceprint.voiceprintFinished3", message = e.message),
            )),
            Err(_) => self.voiceprints.profiles.clear(),
        }
        if let Some(backups) = &done.backups {
            self.voiceprints.backups.clone_from(backups);
        }
        if let Some(reason) = &done.auto_backup {
            events.push(notice(
                NoticeLevel::Warning,
                "voiceprintBackupFailed",
                tr!("appVoiceprint.voiceprintFinished4", reason = reason),
            ));
        }
        match (&done.op, &done.outcome) {
            (VoiceprintOp::Backup { passphrase }, Ok(made)) => events.push(notice(
                NoticeLevel::Info,
                "voiceprintBackedUp",
                String::from(match (passphrase, made) {
                    (Some(_), _) => tr!("appVoiceprint.voiceprintFinished5"),
                    (None, 0) => tr!("appVoiceprint.voiceprintFinished6"),
                    (None, _) => tr!("appVoiceprint.voiceprintFinished7"),
                }),
            )),
            (VoiceprintOp::Restore { .. }, Ok(_)) => events.push(notice(
                NoticeLevel::Info,
                "voiceprintRestored",
                tr!(
                    "appVoiceprint.voiceprintFinished8",
                    count = self.voiceprints.profiles.len()
                ),
            )),
            (VoiceprintOp::Enroll { name, .. }, Ok(0)) => events.push(notice(
                NoticeLevel::Warning,
                "voiceprintTooShort",
                tr!(
                    "appVoiceprint.voiceprintFinished9",
                    name = name,
                    start = format_args!("{:.0}", ENROLL_SECONDS.start())
                ),
            )),
            (VoiceprintOp::Enroll { name, .. }, Ok(added)) => events.push(notice(
                NoticeLevel::Info,
                "voiceprintEnrolled",
                tr!(
                    "appVoiceprint.voiceprintFinished10",
                    name = name,
                    added = added
                ),
            )),
            (_, Ok(_)) => {}
            (op, Err(e)) => events.push(failure_notice(op, e)),
        }
        events.insert(0, self.voiceprint_event());
        events
    }
}

fn failure_notice(op: &VoiceprintOp, error: &VoiceprintError) -> CoreEvent {
    let what = match op {
        VoiceprintOp::Refresh => tr!("appVoiceprint.failureNotice"),
        VoiceprintOp::Enroll { .. } => tr!("appVoiceprint.failureNotice2"),
        VoiceprintOp::Rename { .. } => tr!("appVoiceprint.failureNotice3"),
        VoiceprintOp::SetActive { .. } => tr!("appVoiceprint.failureNotice4"),
        VoiceprintOp::Delete { .. } => tr!("appVoiceprint.failureNotice5"),
        VoiceprintOp::Backup { .. } => tr!("appVoiceprint.failureNotice6"),
        VoiceprintOp::Restore { .. } => tr!("appVoiceprint.failureNotice7"),
    };
    match error.kind {
        VoiceprintErrorKind::Busy => notice(
            NoticeLevel::Warning,
            "voiceprintBusy",
            tr!("appVoiceprint.failureNotice8", what = what),
        ),
        VoiceprintErrorKind::AccessDenied => notice(
            NoticeLevel::Error,
            "voiceprintAccessDenied",
            tr!("appVoiceprint.failureNotice9", what = what),
        ),
        VoiceprintErrorKind::OtherModel => notice(
            NoticeLevel::Error,
            "voiceprintOtherModel",
            tr!("appVoiceprint.failureNotice13", what = what),
        ),
        VoiceprintErrorKind::NotFound => notice(
            NoticeLevel::Warning,
            "voiceprintNotFound",
            tr!("appVoiceprint.failureNotice10", what = what),
        ),
        VoiceprintErrorKind::NotReady => notice(
            NoticeLevel::Error,
            "voiceprintModelMissing",
            tr!("appVoiceprint.failureNotice11", what = what),
        ),
        VoiceprintErrorKind::Quality => notice(
            NoticeLevel::Warning,
            "voiceprintQualityLow",
            tr!(
                "appVoiceprint.failureNotice12",
                what = what,
                message = error.message
            ),
        ),
        VoiceprintErrorKind::Other => notice(
            NoticeLevel::Error,
            "voiceprintFailed",
            format!("{what}: {}", error.message),
        ),
    }
}

#[cfg(test)]
mod phase_tests {
    use super::PhaseMixer;

    fn mixed(right: impl Fn(f32) -> f32) -> (Vec<f32>, Vec<f32>) {
        let voice: Vec<f32> = (0..4_000_u16)
            .map(|i| (f32::from(i) * 0.09).sin() * 0.3)
            .collect();
        let stereo: Vec<f32> = voice.iter().flat_map(|&v| [v, right(v)]).collect();
        let mut out = Vec::new();
        let mut mixer = PhaseMixer::new(2);
        for part in stereo.chunks(1_000) {
            mixer.add(part, &mut out);
        }
        (voice, out)
    }

    #[test]
    fn 逆につながったチャンネルの声が消えない() {
        let (voice, out) = mixed(|v| -v);
        assert_eq!(out, voice);
        // 同じ向き・片側だけの声は、ただの平均。
        let (voice, out) = mixed(|v| v);
        assert_eq!(out, voice);
        let (voice, out) = mixed(|_| 0.0);
        assert!(
            out.iter()
                .zip(&voice)
                .all(|(o, v)| (o - v / 2.0).abs() < 1e-6)
        );
    }
}
