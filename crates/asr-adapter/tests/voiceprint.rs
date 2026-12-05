//! 声紋ストアの実ライブラリでの結合テスト（既定では実行しない）。
//!
//! ```bash
//! ASR_LIB=<libsherpa_embed_asr.so|dll> ASR_ROOT=<モデル配置ルート> ASR_AUDIO=<wav> \
//!   cargo test -p asr-adapter --test voiceprint -- --ignored --test-threads 1
//! ```

use std::path::{Path, PathBuf};

use asr_adapter::{
    DiarizationBackend, Engine, EngineOptions, Library, VoiceprintStore, VoiceprintStoreOptions,
    sys,
};

fn env(k: &str) -> PathBuf {
    PathBuf::from(std::env::var(k).unwrap_or_else(|_| panic!("{k} を指定する")))
}

struct Fixture {
    library: Library,
    root: PathBuf,
    audio: Vec<f32>,
    rate: u32,
    dir: PathBuf,
}

fn fixture(name: &str) -> Fixture {
    let library = Library::load(&env("ASR_LIB")).expect("ライブラリ");
    let decoded = library.decode_file(&env("ASR_AUDIO")).expect("音声");
    let dir = std::env::temp_dir().join(format!("asr-voiceprint-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Fixture {
        audio: decoded.to_mono(),
        rate: decoded.sample_rate,
        library,
        root: env("ASR_ROOT"),
        dir,
    }
}

impl Fixture {
    fn options(&self) -> VoiceprintStoreOptions {
        VoiceprintStoreOptions {
            store: Some("voiceprints.oed".into()),
            user_dir: Some(self.dir.clone()),
            root: Some(self.root.clone()),
            extra: Vec::new(),
        }
    }

    fn open(&self) -> VoiceprintStore {
        let mut store = self
            .library
            .open_voiceprint_store(&self.options())
            .expect("開く");
        store.status().expect("使える");
        store
    }
}

fn ids(store: &mut VoiceprintStore) -> Vec<String> {
    let mut ids: Vec<String> = store.list().unwrap().into_iter().map(|p| p.id).collect();
    ids.sort();
    ids
}

#[test]
#[ignore = "ASR_LIB / ASR_ROOT / ASR_AUDIO が要る"]
fn enroll_rename_switch_off_and_delete_one_person() {
    let f = fixture("basic");
    if !f.library.info().seal_available {
        eprintln!("この環境は暗号化できないので声紋を扱わない");
        return;
    }
    let mut store = f.open();
    assert_eq!(store.list().unwrap().len(), 0);
    let added = store
        .enroll(&f.audio, f.rate, "yamada", Some("山田"))
        .expect("登録");
    assert!(added > 0, "サンプルが追加される");
    let path = store.path().unwrap();
    assert!(
        path.starts_with(&f.dir) && path.exists(),
        "{}",
        path.display()
    );

    store.rename("yamada", "山田太郎").unwrap();
    store.set_active("yamada", false).unwrap();
    let detail = store.get("yamada").unwrap();
    assert_eq!(detail.profile.name, "山田太郎");
    assert!(!detail.profile.active);
    assert_eq!(detail.samples.len(), detail.profile.samples as usize);

    // 別のハンドルにも同じ内容が見える（ファイルが正本）。
    let mut other = f.open();
    assert_eq!(other.list().unwrap(), store.list().unwrap());

    store.delete("yamada").unwrap();
    assert_eq!(store.list().unwrap().len(), 0);
    let missing = store.get("yamada").unwrap_err();
    assert_eq!(missing.code(), Some(sys::ERR_NOT_FOUND));
    let _ = std::fs::remove_dir_all(&f.dir);
}

#[test]
#[ignore = "ASR_LIB / ASR_ROOT / ASR_AUDIO が要る"]
fn concurrent_writers_keep_each_others_changes() {
    let f = fixture("concurrent");
    if !f.library.info().seal_available {
        return;
    }
    // 2 つのハンドルが交互に変えても、相手の変更を上書きで消さない。
    let (mut a, mut b) = (f.open(), f.open());
    a.enroll(&f.audio, f.rate, "a", None).unwrap();
    b.enroll(&f.audio, f.rate, "b", None).unwrap();
    assert_eq!(ids(&mut a), ["a", "b"]);

    // 同時に書いても両方残る（ファイルロック）。
    let audio = f.audio.clone();
    let rate = f.rate;
    let options = f.options();
    let library = f.library.clone();
    let writers: Vec<_> = ["c", "d", "e"]
        .into_iter()
        .map(|id| {
            let (audio, options, library) = (audio.clone(), options.clone(), library.clone());
            std::thread::spawn(move || {
                let mut store = library.open_voiceprint_store(&options).unwrap();
                store.enroll(&audio, rate, id, None).unwrap();
            })
        })
        .collect();
    for writer in writers {
        writer.join().unwrap();
    }
    assert_eq!(ids(&mut b), ["a", "b", "c", "d", "e"]);
    let _ = std::fs::remove_dir_all(&f.dir);
}

/// 別のプログラムが `<store>.lock` を持ち続けると、10 秒ほどで BUSY になり何も書かない。
#[test]
#[cfg(target_os = "linux")]
#[ignore = "ASR_LIB / ASR_ROOT / ASR_AUDIO が要る（約 10 秒かかる）"]
fn a_store_locked_by_another_program_reports_busy() {
    use std::time::{Duration, Instant};

    let f = fixture("busy");
    if !f.library.info().seal_available {
        return;
    }
    let mut store = f.open();
    store
        .enroll(&f.audio, f.rate, "yamada", Some("山田"))
        .unwrap();
    let lock = PathBuf::from(format!("{}.lock", store.path().unwrap().display()));
    let Ok(mut holder) = std::process::Command::new("flock")
        .arg(&lock)
        .args(["sleep", "15"])
        .spawn()
    else {
        eprintln!("flock コマンドが無いので省く");
        return;
    };
    // flock がロックを取るまで待つ。
    std::thread::sleep(Duration::from_millis(300));
    let started = Instant::now();
    let error = store.rename("yamada", "別名").unwrap_err();
    let waited = started.elapsed();
    let _ = holder.kill();
    let _ = holder.wait();
    assert!(error.is_busy(), "{error}");
    assert!(
        waited >= Duration::from_secs(5),
        "待ってから諦める: {waited:?}"
    );
    assert_eq!(
        store.get("yamada").unwrap().profile.name,
        "山田",
        "何も書かない"
    );
    // ロックが外れれば書ける。
    store.rename("yamada", "別名").unwrap();
    let _ = std::fs::remove_dir_all(&f.dir);
}

/// 管理画面（エンジン無し）で登録した人を、同じストアを指すエンジンが読み直して使う。
#[test]
#[ignore = "ASR_LIB / ASR_ROOT / ASR_AUDIO が要る"]
fn the_engine_reads_people_enrolled_through_the_store() {
    let f = fixture("engine");
    if !f.library.info().seal_available || !f.library.info().diarization_available {
        return;
    }
    let mut options = EngineOptions::offline(&f.root);
    options.diarization = true;
    options.diarization_backend = Some(DiarizationBackend::Native);
    options.voiceprint_store = Some(Path::new("voiceprints.oed").into());
    options.user_dir = Some(f.dir.clone());
    let mut engine = Engine::create(
        &f.library,
        &options,
        Box::new(|_| {}),
        std::sync::Arc::default(),
    )
    .expect("エンジン");
    assert!(engine.voiceprint_available());

    let mut store = f
        .library
        .open_voiceprint_store(&options.voiceprint_store_options())
        .unwrap();
    store
        .enroll(&f.audio, f.rate, "sato", Some("佐藤"))
        .unwrap();
    engine.voiceprint_reload().expect("読み直し");
    let profiles = engine.voiceprint_profiles().unwrap();
    let names: Vec<&str> = profiles
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["name"].as_str())
        .collect();
    assert_eq!(names, ["佐藤"]);
    drop(engine);
    let _ = std::fs::remove_dir_all(&f.dir);
}

/// AT-016: パスフレーズで封印した設定パックで声紋を別の利用者フォルダ（別の PC の鍵）へ移せる。
/// パスフレーズが違えば取り込まず、パックに名前の平文が無い。
#[test]
#[ignore = "ASR_LIB / ASR_ROOT / ASR_AUDIO が要る"]
fn voiceprints_move_to_another_key_with_a_passphrase() {
    let f = fixture("passphrase");
    if !f.library.info().seal_available || !f.library.info().diarization_available {
        return;
    }
    let engine_in = |dir: &Path| {
        let mut options = EngineOptions::offline(&f.root);
        options.diarization = true;
        options.diarization_backend = Some(DiarizationBackend::Native);
        options.voiceprint_store = Some(Path::new("voiceprints.oed").into());
        options.user_dir = Some(dir.to_owned());
        let engine = Engine::create(
            &f.library,
            &options,
            Box::new(|_| {}),
            std::sync::Arc::default(),
        )
        .expect("エンジン");
        (engine, options)
    };
    let names = |engine: &Engine| -> Vec<String> {
        engine
            .voiceprint_profiles()
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["name"].as_str().map(str::to_owned))
            .collect()
    };

    let a = f.dir.join("pc-a");
    std::fs::create_dir_all(&a).unwrap();
    let (mut engine, options) = engine_in(&a);
    let mut store = f
        .library
        .open_voiceprint_store(&options.voiceprint_store_options())
        .unwrap();
    store
        .enroll(&f.audio, f.rate, "sato", Some("佐藤ひみつ"))
        .unwrap();
    drop(store);
    engine.voiceprint_reload().unwrap();
    let pack = f.dir.join("voiceprints.seaset");
    engine
        .export_voiceprints(&pack, "correct horse battery")
        .expect("書き出し");
    drop(engine);
    let bytes = std::fs::read(&pack).unwrap();
    assert!(bytes.starts_with(b"SEASEC01"), "パスフレーズで封印");
    let needle = "佐藤ひみつ".as_bytes();
    assert!(!bytes.windows(needle.len()).any(|w| w == needle));

    // 別の利用者フォルダ（鍵が違う）。
    let b = f.dir.join("pc-b");
    std::fs::create_dir_all(&b).unwrap();
    let (mut engine, _) = engine_in(&b);
    assert_eq!(names(&engine), Vec::<String>::new());
    assert!(
        engine
            .import_voiceprints(&pack, "wrong passphrase")
            .is_err()
    );
    assert_eq!(names(&engine), Vec::<String>::new());
    engine
        .import_voiceprints(&pack, "correct horse battery")
        .expect("取り込み");
    engine.voiceprint_reload().unwrap();
    assert_eq!(names(&engine), ["佐藤ひみつ"]);
    drop(engine);
    // 取り込んだストアは B の鍵で暗号化されている（平文が無い）。
    let stored = std::fs::read(b.join("voiceprints.oed")).unwrap();
    assert!(!stored.windows(needle.len()).any(|w| w == needle));
    let _ = std::fs::remove_dir_all(&f.dir);
}
