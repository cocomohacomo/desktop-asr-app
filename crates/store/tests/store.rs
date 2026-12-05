//! アプリ管理 DB の試験。

use store::{COMMON_DICTIONARY, Store, StoreError, Term, engine_dictionary_json};

fn term(text: &str) -> Term {
    Term {
        term: text.into(),
        reading: None,
        aliases: Vec::new(),
        boost: None,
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
