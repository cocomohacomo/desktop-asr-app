//! 声紋ストアのバックアップ（AT-016: 封印状態の維持・鍵の分離保存・同一 PC での復元・
//! パスフレーズのバックアップからの復元）。
//!
//! 擬似のストアはファイルに「見出し SEAVPE01 + 鍵の番号 + 鍵で XOR した一覧」を書く。
//! 鍵（この PC・この利用者）が違えば開けない。擬似のエンジンはパスフレーズで封印した
//! ファイル（見出し SEASEC01）を書き、同じパスフレーズでだけ取り込める。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app_core::{
    Core, CoreHandle, EngineAvailability, Recognizer, Services, VoiceprintError,
    VoiceprintErrorKind, VoiceprintService, Voiceprints,
};
use contract::{
    Command, CommandResult, CoreEvent, NoticeLevel, RejectCode, VoiceprintBackupKind,
    VoiceprintLibraryView, VoiceprintProfileView, VoiceprintStoreState,
};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

const STORE_MAGIC: &[u8] = b"SEAVPE01";
const PACK_MAGIC: &[u8] = b"SEASEC01";

fn profile(id: &str, name: &str) -> VoiceprintProfileView {
    VoiceprintProfileView {
        id: id.into(),
        display_name: name.into(),
        samples: 2,
        seconds: 6.0,
        active: true,
    }
}

fn seal(key: u8, profiles: &[VoiceprintProfileView]) -> Vec<u8> {
    let mut out = STORE_MAGIC.to_vec();
    out.push(key);
    out.extend(
        serde_json::to_vec(profiles)
            .unwrap()
            .into_iter()
            .map(|b| b ^ key),
    );
    out
}

/// `None` は開けない（鍵が違う・壊れている）。
fn unseal(key: u8, bytes: &[u8]) -> Option<Vec<VoiceprintProfileView>> {
    let body = bytes.strip_prefix(STORE_MAGIC)?;
    let (&k, data) = body.split_first()?;
    if k != key {
        return None;
    }
    serde_json::from_slice(&data.iter().map(|b| b ^ key).collect::<Vec<_>>()).ok()
}

/// 擬似の声紋ストア（ファイルに封印して書く）。
struct FileStore {
    path: PathBuf,
    key: u8,
    profiles: Vec<VoiceprintProfileView>,
    denied: bool,
}

impl FileStore {
    fn open(path: &Path, key: u8) -> Self {
        let mut store = Self {
            path: path.to_owned(),
            key,
            profiles: Vec::new(),
            denied: false,
        };
        store.load();
        store
    }

    fn load(&mut self) {
        let read = std::fs::read(&self.path).ok();
        let opened = read.as_deref().map(|bytes| unseal(self.key, bytes));
        self.denied = matches!(opened, Some(None));
        self.profiles = opened.flatten().unwrap_or_default();
    }

    fn save(&self) -> Result<(), VoiceprintError> {
        if self.denied {
            return Err(VoiceprintError::new(
                VoiceprintErrorKind::AccessDenied,
                "開けない",
            ));
        }
        std::fs::write(&self.path, seal(self.key, &self.profiles))
            .map_err(|e| VoiceprintError::new(VoiceprintErrorKind::Other, e.to_string()))
    }
}

impl Voiceprints for FileStore {
    fn status(&mut self) -> Result<(), VoiceprintError> {
        if self.denied {
            Err(VoiceprintError::new(
                VoiceprintErrorKind::AccessDenied,
                "開けない",
            ))
        } else {
            Ok(())
        }
    }
    fn list(&mut self) -> Result<Vec<VoiceprintProfileView>, VoiceprintError> {
        Ok(self.profiles.clone())
    }
    fn enroll(&mut self, _: &[f32], _: u32, _: &str, _: &str) -> Result<usize, VoiceprintError> {
        unreachable!()
    }
    fn rename(&mut self, id: &str, name: &str) -> Result<(), VoiceprintError> {
        self.load();
        if let Some(p) = self.profiles.iter_mut().find(|p| p.id == id) {
            p.display_name = name.into();
        }
        self.save()
    }
    fn set_active(&mut self, id: &str, active: bool) -> Result<(), VoiceprintError> {
        self.load();
        if let Some(p) = self.profiles.iter_mut().find(|p| p.id == id) {
            p.active = active;
        }
        self.save()
    }
    fn delete(&mut self, id: &str) -> Result<(), VoiceprintError> {
        self.load();
        self.profiles.retain(|p| p.id != id);
        self.save()
    }
    fn store_file(&mut self) -> Option<PathBuf> {
        Some(self.path.clone())
    }
    fn reload(&mut self) -> Result<(), VoiceprintError> {
        self.load();
        Ok(())
    }
}

/// 擬似のエンジン: 声紋ストアと同じファイル・鍵を使い、パスフレーズで封印して書き出す。
struct PackEngine {
    store: PathBuf,
    key: u8,
    reloads: AtomicUsize,
}

fn pack_key(passphrase: &str) -> u8 {
    passphrase
        .bytes()
        .fold(17u8, |a, b| a.wrapping_mul(31).wrapping_add(b))
        | 1
}

impl Recognizer for PackEngine {
    fn new_session(&self) -> Result<(), String> {
        Ok(())
    }
    fn feed(&self, _: Vec<f32>) -> Result<(), String> {
        Ok(())
    }
    fn finish(&self) -> Result<(), String> {
        Ok(())
    }
    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
    fn reload_voiceprints(&self) {
        self.reloads.fetch_add(1, Ordering::AcqRel);
    }
    fn export_voiceprints(&self, path: &Path, passphrase: &str) -> Result<(), String> {
        let bytes = std::fs::read(&self.store).map_err(|e| e.to_string())?;
        let profiles = unseal(self.key, &bytes).ok_or("ストアを開けない")?;
        let key = pack_key(passphrase);
        let mut out = PACK_MAGIC.to_vec();
        out.push(key);
        out.extend(
            serde_json::to_vec(&profiles)
                .unwrap()
                .into_iter()
                .map(|b| b ^ key),
        );
        std::fs::write(path, out).map_err(|e| e.to_string())
    }
    fn import_voiceprints(&self, path: &Path, passphrase: &str) -> Result<(), String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let body = bytes.strip_prefix(PACK_MAGIC).ok_or("形式が違う")?;
        let (&k, data) = body.split_first().ok_or("短い")?;
        if passphrase == "break the store" {
            // 途中まで書いて失敗する。
            std::fs::write(&self.store, b"half").map_err(|e| e.to_string())?;
            return Err("ERR_IO".into());
        }
        if k != pack_key(passphrase) {
            return Err("ERR_ACCESS_DENIED".into());
        }
        let profiles: Vec<VoiceprintProfileView> =
            serde_json::from_slice(&data.iter().map(|b| b ^ k).collect::<Vec<_>>())
                .map_err(|e| e.to_string())?;
        std::fs::write(&self.store, seal(self.key, &profiles)).map_err(|e| e.to_string())
    }
}

/// 1 台の PC（利用者フォルダ・声紋ストアの鍵・アプリ管理領域）。
struct Pc {
    handle: CoreHandle,
    events: Receiver<CoreEvent>,
    engine: Arc<PackEngine>,
    store: PathBuf,
    data: PathBuf,
    _shared: Arc<Mutex<()>>,
}

fn pc(root: &Path, name: &str, key: u8, seed: &[VoiceprintProfileView]) -> Pc {
    let user = root.join(name);
    std::fs::create_dir_all(&user).unwrap();
    let store = user.join("voiceprints.oed");
    if !seed.is_empty() {
        std::fs::write(&store, seal(key, seed)).unwrap();
    }
    // 鍵はストアの隣（ライブラリの `<ストア>.key` の代わり）。
    std::fs::write(user.join("voiceprints.oed.key"), [key]).unwrap();
    let data = user.join("app-data");
    let engine = Arc::new(PackEngine {
        store: store.clone(),
        key,
        reloads: AtomicUsize::new(0),
    });
    let core = Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let handle = CoreHandle::spawn(core);
    let (tx, events) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            recognizer: Some(engine.clone()),
            voiceprints: VoiceprintService::Store(Box::new(FileStore::open(&store, key))),
            data_dir: Some(data.clone()),
            ..Services::default()
        },
        EngineAvailability::Ready,
    );
    Pc {
        handle,
        events,
        engine,
        store,
        data,
        _shared: Arc::default(),
    }
}

fn root(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("app-core-vpb-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn wait_for(rx: &Receiver<CoreEvent>, pred: impl Fn(&CoreEvent) -> bool) -> CoreEvent {
    loop {
        let event = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("イベントが届きません");
        if pred(&event) {
            return event;
        }
    }
}

fn settled(
    rx: &Receiver<CoreEvent>,
    pred: impl Fn(&VoiceprintLibraryView) -> bool,
) -> VoiceprintLibraryView {
    let CoreEvent::VoiceprintsChanged { voiceprints } = wait_for(
        rx,
        |e| matches!(e, CoreEvent::VoiceprintsChanged { voiceprints } if !voiceprints.working && pred(voiceprints)),
    ) else {
        unreachable!()
    };
    voiceprints
}

fn notice(rx: &Receiver<CoreEvent>) -> (NoticeLevel, String, String) {
    let CoreEvent::Notice {
        level,
        code,
        message,
    } = wait_for(rx, |e| matches!(e, CoreEvent::Notice { .. }))
    else {
        unreachable!()
    };
    (level, code, message)
}

fn reject_code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Rejected { code, .. } => Some(*code),
        CommandResult::Accepted => None,
    }
}

fn backup_dir(pc: &Pc) -> PathBuf {
    pc.data.join("backups").join("voiceprints")
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn 同じ_pc_では暗号化したまま世代を残し_戻せる() {
    let root = root("device");
    let a = pc(
        &root,
        "pc-a",
        0x21,
        &[profile("p1", "山田"), profile("p2", "佐藤")],
    );
    // 起動時の読み込みで 1 世代目（ストアの写し）。
    let view = settled(&a.events, |v| v.profiles.len() == 2 && v.backups.len() == 1);
    assert_eq!(view.backups[0].kind, VoiceprintBackupKind::Device);
    assert_eq!(view.backups[0].profiles, 2);

    // 封印状態の維持: 写しはストアのバイト列そのもの（復号していない）。
    let dir = backup_dir(&a);
    let body = std::fs::read(dir.join(format!("{}.oed", view.backups[0].id))).unwrap();
    assert_eq!(body, std::fs::read(&a.store).unwrap());
    assert!(body.starts_with(STORE_MAGIC));
    assert!(!String::from_utf8_lossy(&body).contains("山田"));
    // 鍵の分離保存: 鍵はバックアップの置き場に写さない。
    assert!(
        files(&dir).iter().all(|n| Path::new(n)
            .extension()
            .is_none_or(|e| !e.eq_ignore_ascii_case("key"))),
        "{:?}",
        files(&dir)
    );

    // 変更のたびに世代が増える（変わらなければ増えない）。
    a.handle.execute(Command::DeleteVoiceprint {
        profile_id: "p2".into(),
    });
    let view = settled(&a.events, |v| v.profiles.len() == 1 && v.backups.len() == 2);
    assert_eq!(view.backups[0].profiles, 1);
    assert_eq!(
        a.handle
            .execute(Command::BackupVoiceprints { passphrase: None }),
        CommandResult::Accepted
    );
    settled(&a.events, |_| true);
    let (_, code, message) = notice(&a.events);
    assert_eq!(code, "voiceprintBackedUp");
    assert!(message.contains("変わっていません"), "{message}");

    // 2 人いた世代へ戻す。
    let two = view.backups[1].id.clone();
    assert_eq!(
        reject_code(&a.handle.execute(Command::RestoreVoiceprints {
            backup_id: Some("vp-none".into()),
            path: None,
            passphrase: None,
        })),
        Some(RejectCode::UnknownItem)
    );
    for (backup_id, path) in [
        (None, None),
        (Some("vp-1".to_owned()), Some("x.oed".to_owned())),
    ] {
        assert_eq!(
            reject_code(&a.handle.execute(Command::RestoreVoiceprints {
                backup_id,
                path,
                passphrase: None,
            })),
            Some(RejectCode::InvalidSetting)
        );
    }
    let reloads = a.engine.reloads.load(Ordering::Acquire);
    assert_eq!(
        a.handle.execute(Command::RestoreVoiceprints {
            backup_id: Some(two),
            path: None,
            passphrase: None,
        }),
        CommandResult::Accepted
    );
    let view = settled(&a.events, |v| v.profiles.len() == 2);
    assert_eq!(view.state, VoiceprintStoreState::Ready);
    let (level, code, _) = notice(&a.events);
    assert_eq!(
        (level, code.as_str()),
        (NoticeLevel::Info, "voiceprintRestored")
    );
    assert!(
        a.engine.reloads.load(Ordering::Acquire) > reloads,
        "エンジンに読み直させる"
    );
    assert!(
        files(&dir).iter().any(|n| n.starts_with("before-restore-")),
        "戻す前のストアを残す"
    );
    drop(a);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn 別の_pc_の鍵の世代は戻さず_ストアを変えない() {
    let root = root("otherkey");
    let a = pc(&root, "pc-a", 0x31, &[profile("p1", "山田")]);
    let view = settled(&a.events, |v| v.backups.len() == 1);
    let foreign =
        std::fs::read(backup_dir(&a).join(format!("{}.oed", view.backups[0].id))).unwrap();
    let meta = std::fs::read(backup_dir(&a).join(format!("{}.json", view.backups[0].id))).unwrap();
    drop(a);

    // 別の PC（鍵が違う）。バックアップの置き場へ写しを持ち込んでも戻せない。
    let b = pc(&root, "pc-b", 0x45, &[profile("q1", "鈴木")]);
    let view = settled(&b.events, |v| v.backups.len() == 1);
    std::fs::write(backup_dir(&b).join("vp-0000000000001.oed"), &foreign).unwrap();
    std::fs::write(backup_dir(&b).join("vp-0000000000001.json"), &meta).unwrap();
    b.handle.execute(Command::RefreshVoiceprints);
    settled(&b.events, |v| v.backups.len() == 2);
    let before = std::fs::read(&b.store).unwrap();
    assert_eq!(
        b.handle.execute(Command::RestoreVoiceprints {
            backup_id: Some("vp-0000000000001".into()),
            path: None,
            passphrase: None,
        }),
        CommandResult::Accepted
    );
    let after = settled(&b.events, |_| true);
    let (level, code, message) = notice(&b.events);
    assert_eq!(
        (level, code.as_str()),
        (NoticeLevel::Error, "voiceprintAccessDenied"),
        "{message}"
    );
    assert_eq!(std::fs::read(&b.store).unwrap(), before, "ストアは元のまま");
    assert_eq!(after.profiles, view.profiles);
    assert_eq!(after.state, VoiceprintStoreState::Ready);
    drop(b);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn パスフレーズのバックアップは別の_pc_で戻せる() {
    let root = root("passphrase");
    let a = pc(
        &root,
        "pc-a",
        0x52,
        &[profile("p1", "山田"), profile("p2", "佐藤")],
    );
    settled(&a.events, |v| v.backups.len() == 1);
    assert_eq!(
        reject_code(&a.handle.execute(Command::BackupVoiceprints {
            passphrase: Some("short".into())
        })),
        Some(RejectCode::InvalidSetting)
    );
    assert_eq!(
        a.handle.execute(Command::BackupVoiceprints {
            passphrase: Some("correct horse battery".into())
        }),
        CommandResult::Accepted
    );
    let view = settled(&a.events, |v| v.backups.len() == 2);
    let (_, code, message) = notice(&a.events);
    assert_eq!(code, "voiceprintBackedUp");
    assert!(
        message.contains("パスフレーズは保存していません"),
        "{message}"
    );
    let item = view
        .backups
        .iter()
        .find(|b| b.kind == VoiceprintBackupKind::Passphrase)
        .unwrap();
    let pack = backup_dir(&a).join(format!("{}.seaset", item.id));
    let bytes = std::fs::read(&pack).unwrap();
    assert!(bytes.starts_with(PACK_MAGIC));
    assert!(!String::from_utf8_lossy(&bytes).contains("山田"));
    // パスフレーズはどこにも書かない。
    for name in files(&backup_dir(&a)) {
        let content = std::fs::read(backup_dir(&a).join(&name)).unwrap();
        assert!(
            !String::from_utf8_lossy(&content).contains("correct horse"),
            "{name}"
        );
    }
    // 一覧の世代にもパスフレーズが要る。
    assert_eq!(
        reject_code(&a.handle.execute(Command::RestoreVoiceprints {
            backup_id: Some(item.id.clone()),
            path: None,
            passphrase: None,
        })),
        Some(RejectCode::InvalidSetting)
    );
    let moved = root.join("moved.seaset");
    std::fs::copy(&pack, &moved).unwrap();
    drop(a);

    // 別の PC（声紋なし・鍵が違う）。
    let b = pc(&root, "pc-b", 0x63, &[]);
    settled(&b.events, |v| v.state == VoiceprintStoreState::Ready);
    let restore = |passphrase: &str| {
        b.handle.execute(Command::RestoreVoiceprints {
            backup_id: None,
            path: Some(moved.to_string_lossy().into_owned()),
            passphrase: Some(passphrase.into()),
        })
    };
    // パスフレーズが違えば何も変えない。
    assert_eq!(restore("wrong passphrase"), CommandResult::Accepted);
    settled(&b.events, |_| true);
    let (level, code, _) = notice(&b.events);
    assert_eq!(
        (level, code.as_str()),
        (NoticeLevel::Error, "voiceprintFailed")
    );
    assert!(!b.store.exists(), "ストアを作っていない");

    // 途中まで書き換えて失敗しても、前の状態へ戻す（無かったなら消す）。
    assert_eq!(restore("break the store"), CommandResult::Accepted);
    settled(&b.events, |_| true);
    assert_eq!(notice(&b.events).1, "voiceprintFailed");
    assert!(!b.store.exists());

    assert_eq!(restore("correct horse battery"), CommandResult::Accepted);
    let view = settled(&b.events, |v| v.profiles.len() == 2);
    assert_eq!(view.profiles[0].display_name, "山田");
    // 戻した声紋はこの PC の鍵で暗号化されている。
    let kept = std::fs::read(&b.store).unwrap();
    assert!(unseal(0x63, &kept).is_some());
    notice(&b.events);
    assert_eq!(restore("break the store"), CommandResult::Accepted);
    let view = settled(&b.events, |_| true);
    assert_eq!(notice(&b.events).1, "voiceprintFailed");
    assert_eq!(view.profiles.len(), 2);
    assert_eq!(std::fs::read(&b.store).unwrap(), kept);
    drop(b);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn パスフレーズのバックアップには準備済みのエンジンが要る() {
    let root = root("noengine");
    let user = root.join("pc");
    std::fs::create_dir_all(&user).unwrap();
    let store = user.join("voiceprints.oed");
    std::fs::write(&store, seal(9, &[profile("p1", "山田")])).unwrap();
    let handle = CoreHandle::spawn(Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    ));
    let (tx, events) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            voiceprints: VoiceprintService::Store(Box::new(FileStore::open(&store, 9))),
            data_dir: Some(user.join("data")),
            ..Services::default()
        },
        EngineAvailability::Unavailable("モデルが無い".into()),
    );
    settled(&events, |v| v.backups.len() == 1);
    assert_eq!(
        reject_code(&handle.execute(Command::BackupVoiceprints {
            passphrase: Some("long enough passphrase".into())
        })),
        Some(RejectCode::FeatureUnavailable)
    );
    // 端末用はエンジンが無くても作れる。
    assert_eq!(
        handle.execute(Command::BackupVoiceprints { passphrase: None }),
        CommandResult::Accepted
    );
    drop(handle);
    std::fs::remove_dir_all(root).unwrap();
}
