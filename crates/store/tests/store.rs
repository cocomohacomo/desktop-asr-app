//! アプリ管理 DB の試験。

use store::{
    COMMON_DICTIONARY, ImportSummary, ImportedDictionary, Store, StoreError, Term,
    engine_dictionary_json,
};

fn term(text: &str) -> Term {
    Term {
        term: text.into(),
        reading: None,
        aliases: Vec::new(),
        boost: None,
        category: None,
    }
}

#[test]
fn 設定は再び開いても残る() {
    let dir = std::env::temp_dir().join(format!("store-test-{}", rand_suffix()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("app.db");
    {
        let store = Store::open(&path).unwrap();
        assert_eq!(store.setting::<bool>("asr.english").unwrap(), None);
        store.set_setting("asr.english", &true).unwrap();
        store.set_setting("asr.english", &false).unwrap();
        store
            .set_setting("asr.hotwords", &vec!["落石".to_owned()])
            .unwrap();
    }
    let store = Store::open(&path).unwrap();
    assert_eq!(store.setting::<bool>("asr.english").unwrap(), Some(false));
    assert_eq!(
        store.setting::<Vec<String>>("asr.hotwords").unwrap(),
        Some(vec!["落石".to_owned()])
    );
    // 形が合わない値は無かったものとして扱う（既定値を使う）。
    assert_eq!(store.setting::<u32>("asr.hotwords").unwrap(), None);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

fn rand_suffix() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )
}

#[test]
fn 辞書を作り_語を置き換え_消せる() {
    let mut store = Store::open_in_memory().unwrap();
    let list = store.dictionaries().unwrap();
    assert_eq!(list.len(), 1);
    assert!(list[0].common);
    assert_eq!(list[0].id, COMMON_DICTIONARY);

    let extra = store.create_dictionary("医療").unwrap();
    assert!(matches!(
        store.create_dictionary("医療"),
        Err(StoreError::Invalid(_))
    ));
    let terms = vec![
        Term {
            term: "クバネティス".into(),
            reading: Some("くばねてぃす".into()),
            aliases: vec!["kube".into()],
            boost: Some(4.0),
            category: None,
        },
        term("占星学"),
    ];
    store.set_terms(&extra.id, &terms).unwrap();
    assert_eq!(store.terms(&extra.id).unwrap(), terms);
    let list = store.dictionaries().unwrap();
    assert_eq!(list[1].term_count, 2);
    assert_eq!(list[1].name, "医療");

    store.rename_dictionary(&extra.id, "医療用語").unwrap();
    assert_eq!(store.dictionaries().unwrap()[1].name, "医療用語");

    // 規則に合わない語は全体を拒否し、前の語を残す。
    let bad = vec![term("新語"), term("新語")];
    assert!(matches!(
        store.set_terms(&extra.id, &bad),
        Err(StoreError::Invalid(_))
    ));
    assert_eq!(store.terms(&extra.id).unwrap(), terms);

    assert!(matches!(
        store.delete_dictionary(COMMON_DICTIONARY),
        Err(StoreError::Invalid(_))
    ));
    store.delete_dictionary(&extra.id).unwrap();
    assert!(matches!(store.terms(&extra.id), Err(StoreError::NotFound)));
    assert_eq!(store.dictionaries().unwrap().len(), 1);
}

#[test]
fn 語の規則() {
    let mut store = Store::open_in_memory().unwrap();
    let mut reading = term("日向");
    reading.reading = Some("hinata".into());
    let mut boost = term("会談");
    boost.boost = Some(20.0);
    let mut alias = term("落石");
    alias.aliases = vec!["落石".into()];
    for bad in [
        term(""),
        term(" 空白"),
        term("改\n行"),
        reading,
        boost,
        alias,
    ] {
        assert!(
            matches!(
                store.set_terms(COMMON_DICTIONARY, std::slice::from_ref(&bad)),
                Err(StoreError::Invalid(_))
            ),
            "{bad:?}"
        );
    }
    let mut ok = term("日向");
    ok.reading = Some("ひなた".into());
    store.set_terms(COMMON_DICTIONARY, &[ok]).unwrap();
}

#[test]
fn エンジン用の辞書は先の辞書の語を優先する() {
    let mut first = term("占星学");
    first.reading = Some("せんせいがく".into());
    let mut second = term("占星学");
    second.boost = Some(1.0);
    let json = engine_dictionary_json(&[vec![first], vec![second, term("落石")]]).unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        value,
        serde_json::json!([
            {"term": "占星学", "reading": "せんせいがく"},
            {"term": "落石"}
        ])
    );
    assert_eq!(engine_dictionary_json(&[Vec::new()]), None);
}

#[test]
fn 壊れたファイルは作り直さない() {
    let dir = std::env::temp_dir().join(format!("store-bad-{}", rand_suffix()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("app.db");
    std::fs::write(
        &path,
        b"this is not a database at all, just some text bytes....",
    )
    .unwrap();
    let result = Store::open(&path);
    assert!(matches!(result, Err(StoreError::Corrupt(_))), "{result:?}");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"this is not a database at all, just some text bytes...."
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn 取り込みは消さずに合わせ_1つでも合わなければ何も変えない() {
    let mut store = Store::open_in_memory().unwrap();
    let mut existing = term("占星学");
    existing.reading = Some("せんせいがく".into());
    existing.aliases = vec!["線形学".into()];
    store
        .set_terms(COMMON_DICTIONARY, &[existing, term("落石")])
        .unwrap();
    let medical = store.create_dictionary("医療").unwrap();

    let mut imported = term("占星学");
    imported.reading = Some("ちがう".into());
    imported.aliases = vec!["線形学".into(), "占星額".into()];
    imported.boost = Some(3.0);
    let dictionaries = vec![
        ImportedDictionary {
            name: String::new(),
            common: true,
            terms: vec![imported, term("新語")],
        },
        ImportedDictionary {
            name: "医療".into(),
            common: false,
            terms: vec![term("血圧")],
        },
        ImportedDictionary {
            name: "法律".into(),
            common: false,
            terms: vec![term("判例")],
        },
    ];
    let summary = store
        .import(&[("asr.english", serde_json::json!(true))], &dictionaries)
        .unwrap();
    assert_eq!(
        summary,
        ImportSummary {
            created_dictionaries: 1,
            added_terms: 3,
            merged_terms: 1,
        }
    );
    assert_eq!(store.setting::<bool>("asr.english").unwrap(), Some(true));
    let common = store.terms(COMMON_DICTIONARY).unwrap();
    assert_eq!(common.len(), 3);
    assert_eq!(
        common[0].reading.as_deref(),
        Some("せんせいがく"),
        "今の読みを保つ"
    );
    assert_eq!(common[0].aliases, vec!["線形学", "占星額"]);
    assert_eq!(common[0].boost, Some(3.0));
    assert_eq!(common[2].term, "新語");
    assert_eq!(store.terms(&medical.id).unwrap(), vec![term("血圧")]);
    let names: Vec<String> = store
        .dictionaries()
        .unwrap()
        .into_iter()
        .map(|d| d.name)
        .collect();
    assert_eq!(names.len(), 3);
    assert!(names.contains(&"法律".to_owned()));

    // 2 回目は何も足さない。
    let again = store.import(&[], &dictionaries).unwrap();
    assert_eq!(again, ImportSummary::default());

    // 規則に合わない語が 1 つでもあれば、設定も辞書も変えない。
    let mut bad = term("悪い");
    bad.reading = Some("abc".into());
    let err = store
        .import(
            &[("asr.english", serde_json::json!(false))],
            &[
                ImportedDictionary {
                    name: "新しい".into(),
                    common: false,
                    terms: vec![term("良い")],
                },
                ImportedDictionary {
                    name: String::new(),
                    common: true,
                    terms: vec![bad],
                },
            ],
        )
        .unwrap_err();
    assert!(matches!(err, StoreError::Invalid(_)), "{err}");
    assert_eq!(store.setting::<bool>("asr.english").unwrap(), Some(true));
    assert_eq!(store.dictionaries().unwrap().len(), 3);
    assert_eq!(store.terms(COMMON_DICTIONARY).unwrap().len(), 3);
}

#[test]
fn 使っている最中でも複製でき_複製を確かめられる() {
    let dir = std::env::temp_dir().join(format!("store-backup-{}", rand_suffix()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("app.db");
    let mut store = Store::open(&path).unwrap();
    store.set_terms(COMMON_DICTIONARY, &[term("落石")]).unwrap();
    store.set_setting("asr.english", &true).unwrap();
    let copy = dir.join("copy.db");
    store::backup_file(&path, &copy).unwrap();
    // 複製の後の変更は入らない。
    store
        .set_terms(COMMON_DICTIONARY, &[term("落石"), term("占星学")])
        .unwrap();
    let summary = store::verify_file(&copy).unwrap();
    assert_eq!(summary.dictionaries, vec![("共通辞書".to_owned(), 1)]);
    assert_eq!(summary.settings, 1);
    assert_eq!(store.summary().unwrap().dictionaries[0].1, 2);
    // 既にあるファイルへは書かない。
    assert!(store::backup_file(&path, &copy).is_err());
    // 壊れた・SQLite でないファイルは通らない。
    let bad = dir.join("bad.db");
    std::fs::write(&bad, b"not a database at all, just text bytes here ....").unwrap();
    assert!(store::verify_file(&bad).is_err());
    let empty = dir.join("empty.db");
    rusqlite_free_empty(&empty);
    assert!(store::verify_file(&empty).is_err(), "版の無い DB");
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 空の SQLite ファイル（版の記録なし）。
fn rusqlite_free_empty(path: &std::path::Path) {
    std::fs::write(path, b"").unwrap();
}

#[test]
fn 語の取り込みは同じ用語を最後の値で置き換え無い語を順に足す() {
    let term = |term: &str, reading: &str| Term {
        term: term.into(),
        reading: Some(reading.into()),
        aliases: Vec::new(),
        boost: None,
        category: None,
    };
    let mut terms = vec![term("甲", "コウ"), term("乙", "オツ")];
    let summary = store::merge_terms(
        &mut terms,
        vec![
            term("丙", "ヘイ"),
            term("甲", "カブト"),
            term("丙", "ヒノエ"),
        ],
    );
    assert_eq!((summary.added, summary.replaced), (1, 2));
    assert_eq!(
        terms,
        [
            term("甲", "カブト"),
            term("乙", "オツ"),
            term("丙", "ヒノエ")
        ]
    );
}
