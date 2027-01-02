//! アプリ管理 DB のバックアップ（P7, 基本仕様 16.18.10・16.19.10・16.19.14）。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use app_core::{
    Core, CoreHandle, DB_BACKUP_GENERATIONS, DbBackups, EngineAvailability, Sealer, Services,
};
use contract::{
    AppDbBackupsView, Command, CommandResult, CoreEvent, DictionaryTerm, NoticeLevel, RejectCode,
};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

/// 擬似の封印: 見出しと鍵で XOR する（鍵が違えば開けない）。
struct FakeSealer(u8);

const MAGIC: &[u8] = b"FAKESEAL";

impl Sealer for FakeSealer {
    fn seal(&self, path: &Path, data: &[u8]) -> Result<(), String> {
        let mut out = MAGIC.to_vec();
        out.push(self.0);
        out.extend(data.iter().map(|b| b ^ self.0));
        std::fs::write(path, out).map_err(|e| e.to_string())
    }

    fn unseal(&self, path: &Path) -> Result<Vec<u8>, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let body = bytes.strip_prefix(MAGIC).ok_or("封印されていません")?;
        let (&key, data) = body.split_first().ok_or("短すぎます")?;
        if key != self.0 {
            return Err("別の PC の鍵です".into());
        }
        Ok(data.iter().map(|b| b ^ key).collect())
    }
}

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("app-core-appdb-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn start(data: &Path, sealer: Option<Arc<dyn Sealer>>) -> (CoreHandle, Receiver<CoreEvent>) {
    let core = Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let handle = CoreHandle::spawn(core);
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            data_dir: Some(data.to_path_buf()),
            sealer,
            ..Services::default()
        },
        EngineAvailability::Unavailable("テスト".into()),
    );
    (handle, rx)
}

fn wait_for(rx: &Receiver<CoreEvent>, pred: impl Fn(&CoreEvent) -> bool) -> CoreEvent {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let event = rx
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .expect("イベントが届きません");
        if pred(&event) {
            return event;
        }
    }
}

fn wait_backups(
    rx: &Receiver<CoreEvent>,
    pred: impl Fn(&AppDbBackupsView) -> bool,
) -> AppDbBackupsView {
    let CoreEvent::AppDbBackupsChanged { backups } = wait_for(
        rx,
        |e| matches!(e, CoreEvent::AppDbBackupsChanged { backups } if pred(backups)),
    ) else {
        unreachable!()
    };
    backups
}

fn notice(rx: &Receiver<CoreEvent>, wanted: &str) -> (NoticeLevel, String) {
    let CoreEvent::Notice { level, message, .. } = wait_for(
        rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == wanted),
    ) else {
        unreachable!()
    };
    (level, message)
}

fn term(text: &str) -> DictionaryTerm {
    DictionaryTerm {
        term: text.into(),
        reading: None,
        aliases: Vec::new(),
        boost: None,
        category: None,
    }
}

fn common_terms(handle: &CoreHandle, rx: &Receiver<CoreEvent>) -> Vec<String> {
    assert_eq!(
        handle.execute(Command::RequestDictionaryTerms {
            dictionary_id: "common".into()
        }),
        CommandResult::Accepted
    );
    let CoreEvent::DictionaryTerms { terms, .. } =
        wait_for(rx, |e| matches!(e, CoreEvent::DictionaryTerms { .. }))
    else {
        unreachable!()
    };
    terms.into_iter().map(|t| t.term).collect()
}

fn reject_code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Rejected { code, .. } => Some(*code),
        CommandResult::Accepted => None,
    }
}

#[test]
fn 起動時と手動で暗号化して作り_戻すと失われる範囲を知らせる() {
    let data = dir("restore");
    let (handle, rx) = start(&data, Some(Arc::new(FakeSealer(0x5a))));
    // 起動時（世代が無い）に作る。
    let first = wait_backups(&rx, |b| !b.working && b.items.len() == 1);
    assert!(first.unavailable.is_none());

    handle.execute(Command::SetDictionaryTerms {
        dictionary_id: "common".into(),
        terms: vec![term("占星学")],
    });
    assert_eq!(
        handle.execute(Command::BackupAppDb),
        CommandResult::Accepted
    );
    let backups = wait_backups(&rx, |b| !b.working && b.items.len() == 2);
    notice(&rx, "appDbBackedUp");
    let with_term = backups.items[0].clone();
    assert_eq!((with_term.dictionaries, with_term.terms), (1, 1));

    // 暗号化されている（平文の語が見えない）。
    let dir = data.join("backups").join("app-db");
    let sealed = std::fs::read(dir.join(format!("{}.sealed", with_term.id))).unwrap();
    let needle = "占星学".as_bytes();
    assert!(!sealed.windows(needle.len()).any(|w| w == needle));

    // その後の変更。
    handle.execute(Command::SetDictionaryTerms {
        dictionary_id: "common".into(),
        terms: vec![term("占星学"), term("後で足した語")],
    });
    handle.execute(Command::CreateDictionary {
        name: "医療".into(),
    });
    assert_eq!(
        reject_code(&handle.execute(Command::RestoreAppDb {
            backup_id: "appdb-none".into()
        })),
        Some(RejectCode::UnknownItem)
    );
    assert_eq!(
        handle.execute(Command::RestoreAppDb {
            backup_id: with_term.id.clone()
        }),
        CommandResult::Accepted
    );
    let (level, message) = notice(&rx, "appDbRestored");
    assert_eq!(level, NoticeLevel::Warning);
    assert!(
        message.contains("辞書「医療」") && message.contains("辞書「共通辞書」の 1 語"),
        "{message}"
    );
    assert_eq!(common_terms(&handle, &rx), vec!["占星学"]);
    let aside: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("before-restore-") && !n.contains("-wal") && !n.contains("-shm"))
        .collect();
    assert_eq!(aside.len(), 1, "戻す前の DB を残す");
    drop(handle);
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn 壊れた_db_は残して新しい世代から自動で戻す() {
    let data = dir("recover");
    let (handle, rx) = start(&data, Some(Arc::new(FakeSealer(7))));
    wait_backups(&rx, |b| !b.working && b.items.len() == 1);
    handle.execute(Command::SetDictionaryTerms {
        dictionary_id: "common".into(),
        terms: vec![term("落石")],
    });
    handle.execute(Command::BackupAppDb);
    wait_backups(&rx, |b| !b.working && b.items.len() == 2);
    drop(handle);

    // DB が壊れる。
    let db = data.join("app.db");
    for side in ["app.db-wal", "app.db-shm"] {
        let _ = std::fs::remove_file(data.join(side));
    }
    std::fs::write(&db, b"broken broken broken broken broken broken broken!!").unwrap();

    let (handle, rx) = start(&data, Some(Arc::new(FakeSealer(7))));
    let (level, message) = notice(&rx, "appDbRecovered");
    assert_eq!(level, NoticeLevel::Warning);
    assert!(message.contains("壊れたファイル"), "{message}");
    assert_eq!(common_terms(&handle, &rx), vec!["落石"]);
    let kept = std::fs::read_dir(data.join("backups").join("app-db"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("corrupt-"))
        .count();
    assert_eq!(kept, 1, "壊れたファイルを残す");
    drop(handle);

    // 別の PC の鍵では戻せない: 壊れたまま、空の DB で上書きしない。
    std::fs::write(&db, b"broken again broken again broken again broken again").unwrap();
    for side in ["app.db-wal", "app.db-shm"] {
        let _ = std::fs::remove_file(data.join(side));
    }
    let (handle, rx) = start(&data, Some(Arc::new(FakeSealer(8))));
    notice(&rx, "appDbRecoveryFailed");
    notice(&rx, "settingsUnavailable");
    assert_eq!(
        std::fs::read(&db).unwrap(),
        b"broken again broken again broken again broken again"
    );
    drop(handle);
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn 暗号化できなければ作らない() {
    let data = dir("nosealer");
    let (handle, rx) = start(&data, None);
    wait_backups(&rx, |b| {
        b.unavailable
            .as_deref()
            .is_some_and(|r| r.contains("暗号化"))
    });
    assert_eq!(
        reject_code(&handle.execute(Command::BackupAppDb)),
        Some(RejectCode::FeatureUnavailable)
    );
    drop(handle);
    assert!(!data.join("backups").join("app-db").exists());
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn 世代は上限まで_壊れた世代は戻さない() {
    let data = dir("generations");
    let db = data.join("app.db");
    let mut store = store::Store::open(&db).unwrap();
    let backups = DbBackups::open(&data.join("b"), Arc::new(FakeSealer(1))).unwrap();
    for n in 0..DB_BACKUP_GENERATIONS + 2 {
        store
            .set_terms(
                "common",
                &[store::Term {
                    term: format!("語{n}"),
                    reading: None,
                    aliases: Vec::new(),
                    boost: None,
                    category: None,
                }],
            )
            .unwrap();
        backups.create(&db).unwrap();
    }
    let list = backups.list();
    assert_eq!(list.len(), DB_BACKUP_GENERATIONS);
    assert!(list[0].created_ms >= list[1].created_ms);
    let out = data.join("out.db");
    assert!(backups.extract(&list[0].id, &out).is_ok());
    // 本体を改ざんすると、目録と合わないので戻さない。
    let sealed = data.join("b").join(format!("{}.sealed", list[0].id));
    let mut bytes = std::fs::read(&sealed).unwrap();
    let tail = bytes.len() - 1;
    bytes[tail] ^= 0xff;
    std::fs::write(&sealed, bytes).unwrap();
    let err = backups.extract(&list[0].id, &out).unwrap_err();
    assert!(err.contains("一致しません"), "{err}");
    drop(store);
    std::fs::remove_dir_all(data).unwrap();
}

/// CODE-03: 同時に作っても世代 ID が重ならず、作った世代は全て開け、
/// 上限を超えた分の整理が作成中の世代や他の作成を壊さない。
#[test]
fn concurrent_backups_get_distinct_generations_and_prune_keeps_valid_ones() {
    let data = dir("concurrent");
    let db = data.join("app.db");
    drop(store::Store::open(&db).unwrap());
    let backups = DbBackups::open(&data.join("backups"), Arc::new(FakeSealer(7))).unwrap();
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let backups = backups.clone();
            let db = db.clone();
            std::thread::spawn(move || {
                (0..3)
                    .map(|_| backups.create(&db).map(|info| info.id))
                    .collect::<Result<Vec<_>, _>>()
            })
        })
        .collect();
    let mut created: Vec<String> = workers
        .into_iter()
        .flat_map(|worker| worker.join().unwrap().unwrap())
        .collect();
    created.sort();
    let unique = created.len();
    created.dedup();
    assert_eq!(created.len(), unique, "世代 ID が重なった");
    let listed = backups.list();
    assert!(!listed.is_empty() && listed.len() <= DB_BACKUP_GENERATIONS);
    for info in &listed {
        let out = data.join(format!("{}.check.db", info.id));
        backups.extract(&info.id, &out).unwrap();
    }
    // 作りかけ・予約の残りが無い。
    let leftovers: Vec<String> = std::fs::read_dir(data.join("backups"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            Path::new(n)
                .extension()
                .is_some_and(|e| e == "claim" || e == "tmp")
                || n.contains(".creating.")
        })
        .collect();
    assert_eq!(leftovers, Vec::<String>::new());
    let _ = std::fs::remove_dir_all(data);
}
