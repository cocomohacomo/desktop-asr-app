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

use crate::core::Core;

/// 登録に使う音声の長さの範囲（秒）。ライブラリは無音を除いて 3 秒ごとに 1 サンプルを作る。
pub const ENROLL_SECONDS: std::ops::RangeInclusive<f64> = 3.0..=120.0;

/// 声紋ストアの失敗の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceprintErrorKind {
    /// 別のプログラムが書き込み中（待っても終わらなかった）。何も書いていない。
    Busy,
    /// ストアを開けない（上書きしない）。
    AccessDenied,
    /// その人が居ない。
    NotFound,
    /// 登録に使う話者モデルが無い。
    NotReady,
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
}

fn adapter_error(error: &asr_adapter::AsrError) -> VoiceprintError {
    use asr_adapter::sys;
    let kind = match error.code() {
        Some(sys::ERR_BUSY) => VoiceprintErrorKind::Busy,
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
}

/// アクターへ渡す声紋ストア。
pub enum VoiceprintService {
    Store(Box<dyn Voiceprints>),
    /// 使えない理由（ライブラリが無い、暗号化できない環境）。
    Unavailable(String),
}

impl Default for VoiceprintService {
    fn default() -> Self {
        Self::Unavailable("ASRライブラリが設定されていません。".into())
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
}

/// 操作の結果（操作の後に読み直した一覧を含む）。
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceprintDone {
    pub op: VoiceprintOp,
    /// 変更の結果（登録なら追加したサンプル数）。
    pub outcome: Result<usize, VoiceprintError>,
    pub status: Result<(), VoiceprintError>,
    pub profiles: Result<Vec<VoiceprintProfileView>, VoiceprintError>,
}

impl VoiceprintDone {
    /// 変更がストアに書かれたか（エンジンに読み直させる）。
    pub fn changed(&self) -> bool {
        match (&self.op, &self.outcome) {
            (VoiceprintOp::Refresh, _) | (_, Err(_)) => false,
            (VoiceprintOp::Enroll { .. }, Ok(added)) => *added > 0,
            _ => true,
        }
    }
}

/// 声紋ストアを操作して一覧を読み直す（アクターの声紋スレッドで呼ぶ）。
pub fn run_op(store: &mut dyn Voiceprints, op: VoiceprintOp) -> VoiceprintDone {
    let outcome = match &op {
        VoiceprintOp::Refresh => Ok(0),
        VoiceprintOp::Enroll {
            source,
            start,
            end,
            id,
            name,
        } => read_mono(source, *start, *end)
            .and_then(|(pcm, rate)| store.enroll(&pcm, rate, id, name)),
        VoiceprintOp::Rename { id, name } => store.rename(id, name).map(|()| 0),
        VoiceprintOp::SetActive { id, active } => store.set_active(id, *active).map(|()| 0),
        VoiceprintOp::Delete { id } => store.delete(id).map(|()| 0),
    };
    let status = store.status();
    let profiles = store.list();
    VoiceprintDone {
        op,
        outcome,
        status,
        profiles,
    }
}

#[allow(clippy::cast_precision_loss)] // チャンネル数・フレーム数は小さい
/// 音声の範囲を mono で読む（元のサンプルレートのまま。ライブラリが 16 kHz へ変換する）。
fn read_mono(
    source: &audio::AudioSource,
    start: u64,
    end: u64,
) -> Result<(Vec<f32>, u32), VoiceprintError> {
    let failed = |e: audio::AudioError| {
        VoiceprintError::new(
            VoiceprintErrorKind::Other,
            format!("登録する音声を読めません: {e}"),
        )
    };
    let mut reader = audio::open_source(source).map_err(failed)?;
    let channels = usize::from(reader.channels()).max(1);
    let (mut position, mut raw) = (start, Vec::new());
    let mut mono = Vec::with_capacity(usize::try_from(end - start).unwrap_or(0));
    while position < end {
        raw.clear();
        let want = usize::try_from(end - position)
            .unwrap_or(usize::MAX)
            .min(65_536);
        let n = reader.read_at(position, want, &mut raw).map_err(failed)?;
        if n == 0 {
            break;
        }
        mono.extend(
            raw.chunks(channels)
                .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32),
        );
        position += n as u64;
    }
    Ok((mono, reader.sample_rate()))
}

/// 声紋の状態（Core が持つ。一覧はストアの写し）。
#[derive(Debug, Clone)]
pub struct VoiceprintState {
    pub store: VoiceprintStoreState,
    pub profiles: Vec<VoiceprintProfileView>,
    pub working: bool,
}

impl Default for VoiceprintState {
    fn default() -> Self {
        Self {
            store: VoiceprintStoreState::Unavailable {
                reason: "ASRライブラリが設定されていません。".into(),
            },
            profiles: Vec::new(),
            working: false,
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
                "声紋ストアの前の操作が終わるまでお待ちください。",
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
            return reject(RejectCode::InvariantViolation, "名前を入力してください。");
        }
        if self.recording.is_some() {
            return reject(RejectCode::Locked, "録音中は声紋を登録できません。");
        }
        let Some(audio) = &self.recognition.audio else {
            return reject(RejectCode::FeatureUnavailable, "登録する音声がありません。");
        };
        let (source, rate, frames) = (audio.source.clone(), audio.sample_rate, audio.frames);
        let (start, end) = (from.0, to.0.min(frames));
        if start >= end {
            return reject(RejectCode::NoValidTime, "登録する音声の範囲がありません。");
        }
        #[allow(clippy::cast_precision_loss)] // 2^52 フレームを超える音声は無い
        let seconds = (end - start) as f64 / f64::from(rate.max(1));
        if seconds < *ENROLL_SECONDS.start() {
            return reject(
                RejectCode::NoValidTime,
                format!(
                    "声紋の登録には {:.0} 秒以上の音声が必要です（選んだ範囲は {seconds:.1} 秒）。",
                    ENROLL_SECONDS.start()
                ),
            );
        }
        if seconds > *ENROLL_SECONDS.end() {
            return reject(
                RejectCode::InvariantViolation,
                format!(
                    "一度に登録できるのは {:.0} 秒までです。",
                    ENROLL_SECONDS.end()
                ),
            );
        }
        let id = match profile_id {
            Some(id) if self.profile(id).is_none() => {
                return reject(
                    RejectCode::UnknownVoiceprint,
                    "その人は声紋ストアにいません。",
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
            return reject(RejectCode::InvariantViolation, "名前を入力してください。");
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

    fn known_profile(&self, id: &str) -> Result<(), CommandResult> {
        if self.profile(id).is_some() {
            Ok(())
        } else {
            Err(CommandResult::rejected(
                RejectCode::UnknownVoiceprint,
                "その人は声紋ストアにいません。",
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
                    reason: "声紋ストアを開けません（別のユーザー・PCで作られた、鍵が無い、または改ざんされています）。\
                             元のPC・ユーザーで開いてください。ストアは上書きしません。"
                        .into(),
                }
            }
            Err(e) => VoiceprintStoreState::Unavailable {
                reason: format!("声紋ストアを使えません: {}", e.message),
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
                format!("声紋の一覧を読めません: {}", e.message),
            )),
            Err(_) => self.voiceprints.profiles.clear(),
        }
        match (&done.op, &done.outcome) {
            (VoiceprintOp::Enroll { name, .. }, Ok(0)) => events.push(notice(
                NoticeLevel::Warning,
                "voiceprintTooShort",
                format!(
                    "{name} さんの声紋を登録できませんでした。無音を除いて {:.0} 秒以上の声が必要です。",
                    ENROLL_SECONDS.start()
                ),
            )),
            (VoiceprintOp::Enroll { name, .. }, Ok(added)) => events.push(notice(
                NoticeLevel::Info,
                "voiceprintEnrolled",
                format!("{name} さんの声紋を登録しました（{added} 区間）。"),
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
        VoiceprintOp::Refresh => "声紋ストアを読み込めません",
        VoiceprintOp::Enroll { .. } => "声紋を登録できませんでした",
        VoiceprintOp::Rename { .. } => "名前を変えられませんでした",
        VoiceprintOp::SetActive { .. } => "識別に使うかを変えられませんでした",
        VoiceprintOp::Delete { .. } => "声紋を削除できませんでした",
    };
    match error.kind {
        VoiceprintErrorKind::Busy => notice(
            NoticeLevel::Warning,
            "voiceprintBusy",
            format!(
                "{what}。別のプログラムが声紋ストアを書き込み中です。何も変えていないので、しばらくしてからやり直してください。"
            ),
        ),
        VoiceprintErrorKind::AccessDenied => notice(
            NoticeLevel::Error,
            "voiceprintAccessDenied",
            format!("{what}。声紋ストアを開けません（上書きしません）。"),
        ),
        VoiceprintErrorKind::NotFound => notice(
            NoticeLevel::Warning,
            "voiceprintNotFound",
            format!(
                "{what}。その人は声紋ストアにいません（別のプログラムで削除された可能性があります）。"
            ),
        ),
        VoiceprintErrorKind::NotReady => notice(
            NoticeLevel::Error,
            "voiceprintModelMissing",
            format!("{what}。話者モデルが見つかりません。"),
        ),
        VoiceprintErrorKind::Other => notice(
            NoticeLevel::Error,
            "voiceprintFailed",
            format!("{what}: {}", error.message),
        ),
    }
}
