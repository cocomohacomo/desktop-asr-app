//! 声紋ストアの操作（APP-12, 16.37.3）。ストアは擬似実装で、ライブラリとの結合は
//! asr-adapter の `voiceprint` テストで確かめる。

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app_core::{
    Core, CoreHandle, EngineAvailability, FileLoader, Recognizer, Services, VoiceprintError,
    VoiceprintErrorKind, VoiceprintService, Voiceprints,
};
use contract::{
    Command, CommandResult, CoreEvent, NoticeLevel, RejectCode, SamplePos, VoiceprintLibraryView,
    VoiceprintProfileView, VoiceprintStoreState,
};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

const RATE: u32 = 16_000;

/// `pauses` が偽なら間の無い一定の音（声と雑音の区別が付かない）。
fn write_wav_with(path: &Path, frames: u32, channels: u16, pauses: bool) {
    let data_len = frames * 2 * u32::from(channels);
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * 2 * u32::from(channels)).to_le_bytes());
    bytes.extend_from_slice(&(2 * channels).to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        // 声: 左 0.5・右 -0.25（逆につながった右）→ 右を返して足すので mono は 0.375。2 秒ごとに最後の 0.25 秒は小さな音（間）にし、
        // 登録の品質検査（声の長さ・雑音との差）が声として数えられるようにする。
        let pause = pauses && (i / (RATE / 4)) % 8 == 7;
        let (left, right) = if pause {
            (16i16, -8i16)
        } else {
            (16_384, -8_192)
        };
        bytes.extend_from_slice(&left.to_le_bytes());
        if channels == 2 {
            bytes.extend_from_slice(&right.to_le_bytes());
        }
    }
    std::fs::write(path, bytes).unwrap();
}

/// 擬似ストア。`next_error` を設定すると次の変更が失敗する。`gate` で操作を止められる。
#[derive(Default)]
struct Store {
    profiles: Vec<VoiceprintProfileView>,
    enrolled: Vec<(usize, u32, f32)>,
    next_error: Option<VoiceprintErrorKind>,
    denied: bool,
    /// 声が無い音声として扱う（ライブラリが無音を除くと何も残らない）。
    silent: bool,
}

#[derive(Clone, Default)]
struct FakeStore {
    state: Arc<Mutex<Store>>,
    gate: Arc<Mutex<()>>,
}

impl FakeStore {
    fn fail_next(&self, kind: VoiceprintErrorKind) {
        self.state.lock().unwrap().next_error = Some(kind);
    }

    fn change(
        &self,
        f: impl FnOnce(&mut Store) -> Result<usize, VoiceprintError>,
    ) -> Result<usize, VoiceprintError> {
        let _gate = self.gate.lock().unwrap();
        let mut state = self.state.lock().unwrap();
        if let Some(kind) = state.next_error.take() {
            return Err(VoiceprintError::new(kind, "擬似的な失敗"));
        }
        f(&mut state)
    }
}

impl Voiceprints for FakeStore {
    fn status(&mut self) -> Result<(), VoiceprintError> {
        if self.state.lock().unwrap().denied {
            Err(VoiceprintError::new(
                VoiceprintErrorKind::AccessDenied,
                "開けない",
            ))
        } else {
            Ok(())
        }
    }

    fn list(&mut self) -> Result<Vec<VoiceprintProfileView>, VoiceprintError> {
        Ok(self.state.lock().unwrap().profiles.clone())
    }

    fn enroll(
        &mut self,
        samples: &[f32],
        sample_rate: u32,
        id: &str,
        name: &str,
    ) -> Result<usize, VoiceprintError> {
        self.change(|s| {
            let added = if s.silent {
                0
            } else {
                samples.len() / (3 * sample_rate as usize)
            };
            s.enrolled.push((samples.len(), sample_rate, samples[0]));
            if added > 0 {
                match s.profiles.iter_mut().find(|p| p.id == id) {
                    Some(p) => p.samples += added as u32,
                    None => s.profiles.push(VoiceprintProfileView {
                        id: id.into(),
                        display_name: name.into(),
                        samples: added as u32,
                        seconds: samples.len() as f64 / f64::from(sample_rate),
                        active: true,
                    }),
                }
            }
            Ok(added)
        })
    }

    fn rename(&mut self, id: &str, name: &str) -> Result<(), VoiceprintError> {
        self.change(|s| {
            let p = s.profiles.iter_mut().find(|p| p.id == id).unwrap();
            p.display_name = name.into();
            Ok(0)
        })
        .map(drop)
    }

    fn set_active(&mut self, id: &str, active: bool) -> Result<(), VoiceprintError> {
        self.change(|s| {
            s.profiles.iter_mut().find(|p| p.id == id).unwrap().active = active;
            Ok(0)
        })
        .map(drop)
    }

    fn delete(&mut self, id: &str) -> Result<(), VoiceprintError> {
        self.change(|s| {
            s.profiles.retain(|p| p.id != id);
            Ok(0)
        })
        .map(drop)
    }
}

/// 読み直しの回数だけ数える認識器。
#[derive(Default)]
struct Reloads(AtomicUsize);

impl Recognizer for Reloads {
    fn new_session(&self) -> Result<(), String> {
        Ok(())
    }
    fn feed(&self, _samples: Vec<f32>) -> Result<(), String> {
        Ok(())
    }
    fn finish(&self) -> Result<(), String> {
        Ok(())
    }
    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
    fn reload_voiceprints(&self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}

struct Setup {
    handle: CoreHandle,
    events: Receiver<CoreEvent>,
    store: FakeStore,
    reloads: Arc<Reloads>,
    dir: PathBuf,
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn wait_for(rx: &Receiver<CoreEvent>, pred: impl Fn(&CoreEvent) -> bool) -> CoreEvent {
    loop {
        let event = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("イベントが届きません");
        if pred(&event) {
            return event;
        }
    }
}

/// 操作が終わった後の声紋の状態（`working` でないもの）。
fn settled(rx: &Receiver<CoreEvent>) -> VoiceprintLibraryView {
    match wait_for(
        rx,
        |e| matches!(e, CoreEvent::VoiceprintsChanged { voiceprints } if !voiceprints.working),
    ) {
        CoreEvent::VoiceprintsChanged { voiceprints } => voiceprints,
        _ => unreachable!(),
    }
}

/// 取り付けの後の状態（購読開始時のスナップショットは「未設定」なので読み飛ばす）。
fn attached(rx: &Receiver<CoreEvent>) -> VoiceprintLibraryView {
    loop {
        let view = settled(rx);
        let initial = matches!(&view.state, VoiceprintStoreState::Unavailable { reason } if reason.contains("ASRライブラリ"));
        if !initial {
            return view;
        }
    }
}

fn notice(rx: &Receiver<CoreEvent>) -> (NoticeLevel, String) {
    match wait_for(rx, |e| matches!(e, CoreEvent::Notice { .. })) {
        CoreEvent::Notice { level, code, .. } => (level, code),
        _ => unreachable!(),
    }
}

fn reject_code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Rejected { code, .. } => Some(*code),
        CommandResult::Accepted => None,
    }
}

fn setup(name: &str, service: impl FnOnce(&FakeStore) -> VoiceprintService) -> Setup {
    let dir = std::env::temp_dir().join(format!("app-core-vp-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let core = Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let handle = CoreHandle::spawn(core);
    let (tx, events) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let store = FakeStore::default();
    let reloads = Arc::new(Reloads::default());
    handle.attach(
        Services {
            recognizer: Some(reloads.clone()),
            loader: Some(Arc::new(FileLoader)),
            voiceprints: service(&store),
            ..Services::default()
        },
        EngineAvailability::Ready,
    );
    Setup {
        handle,
        events,
        store,
        reloads,
        dir,
    }
}

fn with_store(name: &str) -> Setup {
    let s = setup(name, |store| {
        VoiceprintService::Store(Box::new(store.clone()))
    });
    assert_eq!(attached(&s.events).state, VoiceprintStoreState::Ready);
    s
}

fn import(s: &Setup, seconds: u32, channels: u16) {
    import_with(s, seconds, channels, true);
}

fn import_with(s: &Setup, seconds: u32, channels: u16, pauses: bool) {
    let wav = s.dir.join("a.wav");
    write_wav_with(&wav, RATE * seconds, channels, pauses);
    let path = wav.to_string_lossy().into_owned();
    assert_eq!(
        s.handle.execute(Command::ImportAudio { path }),
        CommandResult::Accepted
    );
}

fn enroll(s: &Setup, id: Option<&str>, name: &str, from: f64, to: f64) -> CommandResult {
    s.handle.execute(Command::EnrollVoiceprint {
        profile_id: id.map(Into::into),
        display_name: name.into(),
        from: SamplePos((from * f64::from(RATE)) as u64),
        to: SamplePos((to * f64::from(RATE)) as u64),
    })
}

#[test]
fn without_a_store_the_feature_is_unavailable_with_its_reason() {
    let s = setup("none", |_| {
        VoiceprintService::Unavailable("この環境では声紋を暗号化できません。".into())
    });
    let view = attached(&s.events);
    assert_eq!(
        view.state,
        VoiceprintStoreState::Unavailable {
            reason: "この環境では声紋を暗号化できません。".into()
        }
    );
    for command in [
        Command::RefreshVoiceprints,
        Command::DeleteVoiceprint {
            profile_id: "a".into(),
        },
    ] {
        assert_eq!(
            reject_code(&s.handle.execute(command)),
            Some(RejectCode::FeatureUnavailable)
        );
    }
}

#[test]
fn enroll_a_range_of_the_document_audio() {
    let s = with_store("enroll");
    // 音声が無ければ登録できない。
    assert_eq!(
        reject_code(&enroll(&s, None, "山田", 0.0, 4.0)),
        Some(RejectCode::FeatureUnavailable)
    );
    import(&s, 6, 2);
    // 3 秒未満・名前なし・知らない人は受け付けない。
    assert_eq!(
        reject_code(&enroll(&s, None, "山田", 1.0, 3.5)),
        Some(RejectCode::NoValidTime)
    );
    assert_eq!(
        reject_code(&enroll(&s, None, "  ", 0.0, 4.0)),
        Some(RejectCode::InvariantViolation)
    );
    assert_eq!(
        reject_code(&enroll(&s, Some("nobody"), "山田", 0.0, 4.0)),
        Some(RejectCode::UnknownVoiceprint)
    );

    assert_eq!(
        enroll(&s, None, " 山田 ", 1.0, 5.0),
        CommandResult::Accepted
    );
    let view = settled(&s.events);
    assert_eq!(view.profiles.len(), 1);
    assert_eq!(view.profiles[0].display_name, "山田");
    assert_eq!(
        notice(&s.events),
        (NoticeLevel::Info, "voiceprintEnrolled".into())
    );
    // 元のサンプルレートのまま、選んだ範囲を mono にして渡す（逆の右は打ち消し合わない）。
    let enrolled = s.store.state.lock().unwrap().enrolled.clone();
    assert_eq!(enrolled.len(), 1);
    assert_eq!(enrolled[0].0, 4 * RATE as usize);
    assert_eq!(enrolled[0].1, RATE);
    assert!((enrolled[0].2 - 0.375).abs() < 1e-3, "{}", enrolled[0].2);
    assert_eq!(
        s.reloads.0.load(Ordering::Acquire),
        1,
        "エンジンに読み直させる"
    );

    // 同じ人への追加登録。
    let id = view.profiles[0].id.clone();
    assert_eq!(
        enroll(&s, Some(&id), "山田", 0.0, 6.0),
        CommandResult::Accepted
    );
    assert_eq!(settled(&s.events).profiles[0].samples, 3);
}

#[test]
fn rename_switch_off_and_delete() {
    let s = with_store("edit");
    import(&s, 4, 1);
    assert_eq!(enroll(&s, None, "佐藤", 0.0, 4.0), CommandResult::Accepted);
    let id = settled(&s.events).profiles[0].id.clone();

    assert_eq!(
        s.handle.execute(Command::RenameVoiceprint {
            profile_id: id.clone(),
            display_name: "佐藤花子".into(),
        }),
        CommandResult::Accepted
    );
    assert_eq!(settled(&s.events).profiles[0].display_name, "佐藤花子");
    assert_eq!(
        s.handle.execute(Command::SetVoiceprintActive {
            profile_id: id.clone(),
            active: false,
        }),
        CommandResult::Accepted
    );
    assert!(!settled(&s.events).profiles[0].active);
    assert_eq!(
        s.handle.execute(Command::DeleteVoiceprint {
            profile_id: id.clone(),
        }),
        CommandResult::Accepted
    );
    assert_eq!(settled(&s.events).profiles.len(), 0);
    assert_eq!(s.reloads.0.load(Ordering::Acquire), 4);
    assert_eq!(
        reject_code(
            &s.handle
                .execute(Command::DeleteVoiceprint { profile_id: id })
        ),
        Some(RejectCode::UnknownVoiceprint)
    );
}

#[test]
fn another_program_writing_the_store_is_reported_and_nothing_changes() {
    let s = with_store("busy");
    import(&s, 4, 1);
    assert_eq!(enroll(&s, None, "佐藤", 0.0, 4.0), CommandResult::Accepted);
    let id = settled(&s.events).profiles[0].id.clone();
    let reloads = s.reloads.0.load(Ordering::Acquire);

    s.store.fail_next(VoiceprintErrorKind::Busy);
    assert_eq!(
        s.handle.execute(Command::RenameVoiceprint {
            profile_id: id,
            display_name: "別名".into(),
        }),
        CommandResult::Accepted
    );
    let view = settled(&s.events);
    assert_eq!(view.state, VoiceprintStoreState::Ready);
    assert_eq!(view.profiles[0].display_name, "佐藤");
    assert_eq!(
        notice(&s.events),
        (NoticeLevel::Warning, "voiceprintBusy".into())
    );
    assert_eq!(
        s.reloads.0.load(Ordering::Acquire),
        reloads,
        "変わっていない"
    );
}

#[test]
fn one_operation_at_a_time() {
    let s = with_store("serial");
    import(&s, 4, 1);
    let gate = s.store.gate.lock().unwrap();
    assert_eq!(enroll(&s, None, "佐藤", 0.0, 4.0), CommandResult::Accepted);
    assert_eq!(
        reject_code(&s.handle.execute(Command::RefreshVoiceprints)),
        Some(RejectCode::VoiceprintBusy)
    );
    drop(gate);
    assert_eq!(settled(&s.events).profiles.len(), 1);
    assert_eq!(
        s.handle.execute(Command::RefreshVoiceprints),
        CommandResult::Accepted
    );
}

/// 前の話者モデルの声紋が残っていると足せない。全員を消せば登録できるので、一覧は使えるままにする。
#[test]
fn voiceprints_of_the_old_speaker_model_refuse_a_new_one_but_stay_usable() {
    let s = with_store("other-model");
    import(&s, 4, 1);
    s.store.fail_next(VoiceprintErrorKind::OtherModel);
    assert_eq!(enroll(&s, None, "佐藤", 0.0, 4.0), CommandResult::Accepted);
    assert_eq!(settled(&s.events).state, VoiceprintStoreState::Ready);
    assert_eq!(
        notice(&s.events),
        (NoticeLevel::Error, "voiceprintOtherModel".into())
    );
}

#[test]
fn a_store_that_cannot_be_opened_is_read_only() {
    let s = setup("denied", |store| {
        store.state.lock().unwrap().denied = true;
        VoiceprintService::Store(Box::new(store.clone()))
    });
    assert!(matches!(
        attached(&s.events).state,
        VoiceprintStoreState::AccessDenied { .. }
    ));
    import(&s, 4, 1);
    assert_eq!(
        reject_code(&enroll(&s, None, "佐藤", 0.0, 4.0)),
        Some(RejectCode::FeatureUnavailable)
    );
    // 鍵を戻したら読み直せる。
    s.store.state.lock().unwrap().denied = false;
    assert_eq!(
        s.handle.execute(Command::RefreshVoiceprints),
        CommandResult::Accepted
    );
    assert_eq!(settled(&s.events).state, VoiceprintStoreState::Ready);
}

#[test]
fn too_little_voice_is_reported() {
    let s = with_store("short");
    import(&s, 4, 1);
    // 範囲は 3 秒以上でも、無音を除くと声が足りない。
    s.store.state.lock().unwrap().silent = true;
    assert_eq!(enroll(&s, None, "佐藤", 0.0, 4.0), CommandResult::Accepted);
    let view = settled(&s.events);
    assert_eq!(view.profiles.len(), 0);
    assert_eq!(
        notice(&s.events),
        (NoticeLevel::Warning, "voiceprintTooShort".into())
    );
    assert_eq!(s.reloads.0.load(Ordering::Acquire), 0);
}

#[test]
fn poor_audio_is_reported_with_reasons_and_not_enrolled() {
    let s = with_store("quality");
    // 間の無い一定の音: 声と雑音の区別が付かないので、登録しない。
    import_with(&s, 6, 1, false);
    assert_eq!(enroll(&s, None, "佐藤", 0.0, 6.0), CommandResult::Accepted);
    let view = settled(&s.events);
    assert_eq!(view.profiles.len(), 0);
    assert_eq!(
        notice(&s.events),
        (NoticeLevel::Warning, "voiceprintQualityLow".into())
    );
    assert_eq!(s.store.state.lock().unwrap().enrolled.len(), 0);
}
