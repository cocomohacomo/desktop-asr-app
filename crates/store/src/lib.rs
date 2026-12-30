//! アプリ管理 DB（SQLite, 基本仕様 10.3・16.20.4）。PC ローカルのアプリ管理領域に置く。
//!
//! - 設定（キーと JSON の値）と、用語辞書（共通辞書 1 つ＋追加辞書）を持つ。
//!   声紋の本体は持たない（正本は ASR ライブラリの暗号化声紋ストア, 16.37.3）。
//! - 書き込みはトランザクションで行い、途中で失敗したら何も変えない。
//! - 開けない・壊れている・新しいアプリの DB は、作り直さず（空の DB で黙って上書きしない, 16.19）
//!   エラーを返す。呼び出し側は保存しない状態で動き、利用者に知らせる。
//! - 辞書の語は ASR ライブラリの用語辞書の形（用語・読み・別名・重み）で持つ（ライブラリの
//!   docs/DICTIONARY.md）。エンジンへは [`engine_dictionary_json`] で 1 つのファイルにして渡す。

use messages::tr;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// DB の形の版（`PRAGMA user_version`）。新しい版の DB は開かない。
pub const SCHEMA_VERSION: u32 = 2;
/// 版を 1 つ上げる SQL（`MIGRATIONS[n]` は版 n+1 → n+2）。版を上げるときに足す。
const MIGRATIONS: &[&str] = &[
    // 版 1 → 2: 用語のカテゴリ（UX-12）。
    "ALTER TABLE dictionary_terms ADD COLUMN category TEXT;",
];

/// 移行前のバックアップの名前（`app.db` → `app.db.pre-v1.bak`）。
pub fn pre_migration_backup(db: &Path, from: u32) -> PathBuf {
    let mut name = db
        .file_name()
        .map(std::ffi::OsStr::to_os_string)
        .unwrap_or_default();
    name.push(format!(".pre-v{from}.bak"));
    db.with_file_name(name)
}

/// 版 `from` の DB を最新へ移行する（16.34.5・16.19.10, AT-025）。
/// 先に移行前のバックアップ（`VACUUM INTO`）を作り、移行は 1 つのトランザクションで行う。
/// 失敗すれば DB は元の版のまま。バックアップは消さない（利用者のデータを消さない）。
fn migrate(conn: &mut Connection, from: u32, migrations: &[&str]) -> StoreResult<()> {
    if let Some(path) = conn.path().filter(|p| !p.is_empty()).map(PathBuf::from) {
        let backup = pre_migration_backup(&path, from);
        if !backup.exists() {
            conn.execute("VACUUM INTO ?1", params![backup.to_string_lossy()])?;
        }
    }
    let tx = conn.transaction()?;
    for (n, sql) in migrations.iter().enumerate().skip((from - 1) as usize) {
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", u32::try_from(n).unwrap_or(0) + 2)?;
    }
    tx.commit()?;
    Ok(())
}

/// 共通辞書の ID（全プロジェクトで常に使う, 16.20.4）。
pub const COMMON_DICTIONARY: &str = "common";
/// 辞書の数（共通辞書を含む）の上限。
pub const MAX_DICTIONARIES: usize = 100;
/// 1 つの辞書の語数の上限。
pub const MAX_TERMS: usize = 20_000;
/// 用語・読み・別名・辞書名の文字数の上限。
pub const MAX_TEXT_CHARS: usize = 64;
/// 1 語の別名の数の上限。
pub const MAX_ALIASES: usize = 16;
/// 1 つの辞書に登録できるカテゴリ（語が無くても残す分類）の数の上限。
pub const MAX_CATEGORIES: usize = 500;
/// 登録したカテゴリを置く設定のキー（辞書ごと。後ろに辞書の ID を付ける）。
const CATEGORIES_KEY: &str = "dictionary.categories.";

/// 重みの上限（ライブラリの既定の強さは 4。8 で誤爆が急増する）。
pub const MAX_BOOST: f32 = 10.0;

#[derive(Debug)]
pub enum StoreError {
    /// ファイルを開けない（場所・権限）。
    Open(String),
    /// SQLite のファイルではない・壊れている。
    Corrupt(String),
    /// このアプリより新しい版の DB。
    NewerSchema(u32),
    /// 入力が規則に合わない（利用者に見せる文言）。
    Invalid(String),
    /// 指定した辞書が無い。
    NotFound,
    /// そのほかの SQLite の失敗（ディスク満杯など）。
    Sql(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Open(m) => write!(f, "{}", tr!("store.storeError", m = m)),
            Self::Corrupt(m) => write!(f, "{}", tr!("store.storeError2", m = m)),
            Self::NewerSchema(v) => write!(f, "{}", tr!("store.storeError3", v = v)),
            Self::Invalid(m) => f.write_str(m),
            Self::NotFound => f.write_str(tr!("store.storeError4")),
            Self::Sql(m) => write!(f, "{}", tr!("store.storeError5", m = m)),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        match e.sqlite_error_code() {
            Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase) => {
                Self::Corrupt(e.to_string())
            }
            _ => Self::Sql(e.to_string()),
        }
    }
}

pub type StoreResult<T> = Result<T, StoreError>;

/// 辞書の 1 語（ライブラリの用語辞書の 1 行）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Term {
    /// 認識結果に出したい表記。
    pub term: String,
    /// 読み（ひらがな・カタカナ）。かなで出たときに用語へ置き換える。
    pub reading: Option<String>,
    /// よくある誤記。用語へ置き換える。
    pub aliases: Vec<String>,
    /// デコーダーへの加点（無ければライブラリが長さから決める）。
    pub boost: Option<f32>,
    /// 分類（人名・製品名など。利用者が付ける。エンジンへは渡さない）。
    pub category: Option<String>,
}

/// 辞書の一覧の 1 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictionaryInfo {
    pub id: String,
    pub name: String,
    /// 共通辞書（消せない）。
    pub common: bool,
    pub term_count: usize,
}

/// アプリ管理 DB。
#[derive(Debug)]
pub struct Store {
    conn: Connection,
}

fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

fn check_text(text: &str, what: &str) -> StoreResult<()> {
    if text.trim().is_empty() {
        return Err(StoreError::Invalid(tr!("store.checkText", what = what)));
    }
    if text.trim() != text {
        return Err(StoreError::Invalid(tr!(
            "store.checkText2",
            what = what,
            text = text
        )));
    }
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(StoreError::Invalid(tr!(
            "store.checkText3",
            what = what,
            max_text_chars = MAX_TEXT_CHARS,
            text = text
        )));
    }
    if has_control(text) {
        return Err(StoreError::Invalid(tr!("store.checkText4", what = what)));
    }
    Ok(())
}

fn is_kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{309D}'..='\u{309F}' | '\u{30A1}'..='\u{30FA}' | '\u{30FC}'..='\u{30FF}')
}

/// 語の規則（ライブラリへ渡せる形か）を確かめる。
pub fn check_term(term: &Term) -> StoreResult<()> {
    check_text(&term.term, tr!("store.checkTerm"))?;
    if let Some(reading) = &term.reading {
        check_text(reading, tr!("store.checkTerm2"))?;
        if !reading.chars().all(is_kana) {
            return Err(StoreError::Invalid(tr!(
                "store.checkTerm3",
                term = term.term,
                reading = reading
            )));
        }
    }
    if term.aliases.len() > MAX_ALIASES {
        return Err(StoreError::Invalid(tr!(
            "store.checkTerm4",
            max_aliases = MAX_ALIASES,
            term = term.term
        )));
    }
    for alias in &term.aliases {
        check_text(alias, tr!("store.checkTerm5"))?;
        if alias == &term.term {
            return Err(StoreError::Invalid(tr!(
                "store.checkTerm6",
                term = term.term
            )));
        }
    }
    if let Some(category) = &term.category {
        check_text(category, tr!("store.checkTerm7"))?;
    }
    if let Some(boost) = term.boost
        && !(boost.is_finite() && boost > 0.0 && boost <= MAX_BOOST)
    {
        return Err(StoreError::Invalid(tr!(
            "store.checkTerm8",
            max_boost = MAX_BOOST,
            term = term.term
        )));
    }
    Ok(())
}

/// 辞書の登録カテゴリを確かめる（空・前後の空白・重複は不可）。
pub fn check_categories(categories: &[String]) -> StoreResult<()> {
    if categories.len() > MAX_CATEGORIES {
        return Err(StoreError::Invalid(tr!(
            "store.checkCategories",
            max_categories = MAX_CATEGORIES
        )));
    }
    let mut seen = HashSet::new();
    for category in categories {
        check_text(category, tr!("store.checkTerm7"))?;
        if !seen.insert(category.as_str()) {
            return Err(StoreError::Invalid(tr!(
                "store.checkCategories2",
                category = category
            )));
        }
    }
    Ok(())
}

/// 転記（ほかの辞書への移動・コピー）の結果。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TransferSummary {
    /// 転記先に無かったので足した語。
    pub added: usize,
    /// 転記先の同じ用語を置き換えた語。
    pub replaced: usize,
}

/// 用語から位置を引く表（同じ用語が複数あれば最初のもの）。取り込む語ごとに全体を探さないため。
fn term_positions(terms: &[Term]) -> HashMap<String, usize> {
    let mut positions = HashMap::with_capacity(terms.len());
    for (at, term) in terms.iter().enumerate() {
        positions.entry(term.term.clone()).or_insert(at);
    }
    positions
}

/// `incoming` の語を `terms` に合わせる。同じ用語は置き換え（位置はそのまま）、無ければ後ろへ足す。
pub fn merge_terms(terms: &mut Vec<Term>, incoming: Vec<Term>) -> TransferSummary {
    let mut summary = TransferSummary::default();
    let mut positions = term_positions(terms);
    for term in incoming {
        if let Some(&at) = positions.get(&term.term) {
            terms[at] = term;
            summary.replaced += 1;
        } else {
            positions.insert(term.term.clone(), terms.len());
            terms.push(term);
            summary.added += 1;
        }
    }
    summary
}

/// 辞書 1 つ分の語を確かめる（同じ用語の重複も不可）。
pub fn check_terms(terms: &[Term]) -> StoreResult<()> {
    if terms.len() > MAX_TERMS {
        return Err(StoreError::Invalid(tr!(
            "store.checkTerms",
            max_terms = MAX_TERMS
        )));
    }
    let mut seen = HashSet::new();
    for term in terms {
        check_term(term)?;
        if !seen.insert(term.term.as_str()) {
            return Err(StoreError::Invalid(tr!(
                "store.checkTerms2",
                term = term.term
            )));
        }
    }
    Ok(())
}

fn new_id() -> String {
    use rand::Rng as _;
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::rng();
    (0..16)
        .map(|_| char::from(CHARS[rng.random_range(0..CHARS.len())]))
        .collect()
}

const SCHEMA: &str = "
CREATE TABLE settings (
    key   TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);
CREATE TABLE dictionaries (
    id     TEXT PRIMARY KEY NOT NULL,
    name   TEXT NOT NULL,
    common INTEGER NOT NULL,
    seq    INTEGER NOT NULL
);
CREATE TABLE dictionary_terms (
    dictionary_id TEXT NOT NULL REFERENCES dictionaries(id) ON DELETE CASCADE,
    position      INTEGER NOT NULL,
    term          TEXT NOT NULL,
    reading       TEXT,
    aliases       TEXT NOT NULL,
    boost         REAL,
    category      TEXT,
    PRIMARY KEY (dictionary_id, position)
);
";

impl Store {
    /// DB を開く（無ければ作る）。壊れていたり新しい版だったりすれば作り直さずにエラー。
    pub fn open(path: &Path) -> StoreResult<Self> {
        let conn = Connection::open(path).map_err(|e| StoreError::Open(e.to_string()))?;
        Self::init(conn)
    }

    /// メモリ上の DB（試験用・保存できないときの代わり）。
    pub fn open_in_memory() -> StoreResult<Self> {
        let conn = Connection::open_in_memory().map_err(|e| StoreError::Open(e.to_string()))?;
        Self::init(conn)
    }

    fn init(mut conn: Connection) -> StoreResult<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        // WAL: 書き込み中の強制終了でも、確定済みのトランザクションを失わない。
        let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;")?;
        let ok: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        if ok != "ok" {
            return Err(StoreError::Corrupt(ok));
        }
        let version: u32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(StoreError::NewerSchema(version));
        }
        if (1..SCHEMA_VERSION).contains(&version) {
            migrate(&mut conn, version, MIGRATIONS)?;
        }
        if version == 0 {
            let tx = conn.transaction()?;
            let tables: u32 = tx.query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table'",
                [],
                |r| r.get(0),
            )?;
            if tables > 0 {
                return Err(StoreError::Corrupt(tr!("store.init").into()));
            }
            tx.execute_batch(SCHEMA)?;
            tx.execute(
                "INSERT INTO dictionaries (id, name, common, seq) VALUES (?1, ?2, 1, 0)",
                params![COMMON_DICTIONARY, tr!("store.init2")],
            )?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        }
        Ok(Self { conn })
    }

    /// 設定の値（無ければ `None`。形が合わなければ `None` として既定値を使わせる）。
    pub fn setting<T: DeserializeOwned>(&self, key: &str) -> StoreResult<Option<T>> {
        let value: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(value.and_then(|v| serde_json::from_str(&v).ok()))
    }

    pub fn set_setting<T: Serialize>(&self, key: &str, value: &T) -> StoreResult<()> {
        let text = serde_json::to_string(value).map_err(|e| StoreError::Sql(e.to_string()))?;
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, text],
        )?;
        Ok(())
    }

    /// 辞書の一覧（共通辞書が先、残りは作った順）。
    pub fn dictionaries(&self) -> StoreResult<Vec<DictionaryInfo>> {
        let mut statement = self.conn.prepare(
            "SELECT d.id, d.name, d.common,
                    (SELECT count(*) FROM dictionary_terms t WHERE t.dictionary_id = d.id)
             FROM dictionaries d ORDER BY d.common DESC, d.seq",
        )?;
        let rows = statement.query_map([], |r| {
            Ok(DictionaryInfo {
                id: r.get(0)?,
                name: r.get(1)?,
                common: r.get::<_, i64>(2)? != 0,
                term_count: usize::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn exists(tx: &Transaction<'_>, id: &str) -> StoreResult<bool> {
        Ok(tx
            .query_row(
                "SELECT common FROM dictionaries WHERE id = ?1",
                params![id],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .is_some())
    }

    fn check_name(tx: &Transaction<'_>, name: &str, except: Option<&str>) -> StoreResult<()> {
        check_text(name, tr!("store.checkName"))?;
        let same: Option<String> = tx
            .query_row(
                "SELECT id FROM dictionaries WHERE name = ?1",
                params![name],
                |r| r.get(0),
            )
            .optional()?;
        match same {
            Some(id) if Some(id.as_str()) != except => {
                Err(StoreError::Invalid(tr!("store.checkName2", name = name)))
            }
            _ => Ok(()),
        }
    }

    /// 追加辞書を作る（中身は空）。
    pub fn create_dictionary(&mut self, name: &str) -> StoreResult<DictionaryInfo> {
        let tx = self.conn.transaction()?;
        Self::check_name(&tx, name, None)?;
        let count: i64 = tx.query_row("SELECT count(*) FROM dictionaries", [], |r| r.get(0))?;
        if usize::try_from(count).unwrap_or(usize::MAX) >= MAX_DICTIONARIES {
            return Err(StoreError::Invalid(tr!(
                "store.createDictionary",
                max_dictionaries = MAX_DICTIONARIES
            )));
        }
        let mut id = new_id();
        while Self::exists(&tx, &id)? {
            id = new_id();
        }
        tx.execute(
            "INSERT INTO dictionaries (id, name, common, seq)
             VALUES (?1, ?2, 0, (SELECT coalesce(max(seq), 0) + 1 FROM dictionaries))",
            params![id, name],
        )?;
        tx.commit()?;
        Ok(DictionaryInfo {
            id,
            name: name.to_owned(),
            common: false,
            term_count: 0,
        })
    }

    pub fn rename_dictionary(&mut self, id: &str, name: &str) -> StoreResult<()> {
        let tx = self.conn.transaction()?;
        if !Self::exists(&tx, id)? {
            return Err(StoreError::NotFound);
        }
        Self::check_name(&tx, name, Some(id))?;
        tx.execute(
            "UPDATE dictionaries SET name = ?2 WHERE id = ?1",
            params![id, name],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// 辞書に登録したカテゴリ（語が無くても残す分類。登録順）。
    pub fn categories(&self, id: &str) -> StoreResult<Vec<String>> {
        Ok(self
            .setting::<Vec<String>>(&format!("{CATEGORIES_KEY}{id}"))?
            .unwrap_or_default())
    }

    /// 登録カテゴリを置き換える。`terms` があれば語も同じトランザクションで置き換える
    /// （カテゴリの改名・削除で語の分類も変えるとき）。どちらかが規則に合わなければ何も変えない。
    pub fn set_categories(
        &mut self,
        id: &str,
        categories: &[String],
        terms: Option<&[Term]>,
    ) -> StoreResult<()> {
        check_categories(categories)?;
        if let Some(terms) = terms {
            check_terms(terms)?;
        }
        let tx = self.conn.transaction()?;
        if !Self::exists(&tx, id)? {
            return Err(StoreError::NotFound);
        }
        let text = serde_json::to_string(categories).map_err(|e| StoreError::Sql(e.to_string()))?;
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![format!("{CATEGORIES_KEY}{id}"), text],
        )?;
        if let Some(terms) = terms {
            Self::write_terms(&tx, id, terms)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// `names` の語を `from` から `to` へ写す（`remove` なら `from` から消す＝移動）。
    /// 転記先の同じ用語は置き換える。全体を確かめてから 1 つのトランザクションで書く。
    pub fn transfer_terms(
        &mut self,
        from: &str,
        to: &str,
        names: &[String],
        remove: bool,
    ) -> StoreResult<TransferSummary> {
        if from == to {
            return Err(StoreError::Invalid(tr!("store.transferTerms").into()));
        }
        let tx = self.conn.transaction()?;
        if !Self::exists(&tx, from)? || !Self::exists(&tx, to)? {
            return Err(StoreError::NotFound);
        }
        let mut source = Self::terms_in(&tx, from)?;
        let wanted: HashSet<&str> = names.iter().map(String::as_str).collect();
        let picked: Vec<Term> = source
            .iter()
            .filter(|t| wanted.contains(t.term.as_str()))
            .cloned()
            .collect();
        if picked.is_empty() {
            return Err(StoreError::Invalid(tr!("store.transferTerms2").into()));
        }
        let mut target = Self::terms_in(&tx, to)?;
        let summary = merge_terms(&mut target, picked);
        check_terms(&target)?;
        Self::write_terms(&tx, to, &target)?;
        if remove {
            source.retain(|t| !wanted.contains(t.term.as_str()));
            Self::write_terms(&tx, from, &source)?;
        }
        tx.commit()?;
        Ok(summary)
    }

    /// 追加辞書を消す（語ごと）。共通辞書は消せない。
    pub fn delete_dictionary(&mut self, id: &str) -> StoreResult<()> {
        if id == COMMON_DICTIONARY {
            return Err(StoreError::Invalid(tr!("store.deleteDictionary").into()));
        }
        let tx = self.conn.transaction()?;
        if !Self::exists(&tx, id)? {
            return Err(StoreError::NotFound);
        }
        tx.execute("DELETE FROM dictionaries WHERE id = ?1", params![id])?;
        tx.execute(
            "DELETE FROM settings WHERE key = ?1",
            params![format!("{CATEGORIES_KEY}{id}")],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// 辞書の語（登録順）。
    pub fn terms(&self, id: &str) -> StoreResult<Vec<Term>> {
        let found: Option<i64> = self
            .conn
            .query_row(
                "SELECT common FROM dictionaries WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        if found.is_none() {
            return Err(StoreError::NotFound);
        }
        let mut statement = self.conn.prepare(
            "SELECT term, reading, aliases, boost, category FROM dictionary_terms
             WHERE dictionary_id = ?1 ORDER BY position",
        )?;
        let rows = statement.query_map(params![id], |r| {
            let aliases: String = r.get(2)?;
            Ok(Term {
                term: r.get(0)?,
                reading: r.get(1)?,
                aliases: serde_json::from_str(&aliases).unwrap_or_default(),
                #[allow(clippy::cast_possible_truncation)] // 保存した値は f32 の範囲
                boost: r.get::<_, Option<f64>>(3)?.map(|b| b as f32),
                category: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 辞書の語を全部置き換える（全体を確かめてから 1 つのトランザクションで）。
    pub fn set_terms(&mut self, id: &str, terms: &[Term]) -> StoreResult<()> {
        check_terms(terms)?;
        let tx = self.conn.transaction()?;
        if !Self::exists(&tx, id)? {
            return Err(StoreError::NotFound);
        }
        Self::write_terms(&tx, id, terms)?;
        tx.commit()?;
        Ok(())
    }

    fn write_terms(tx: &Transaction<'_>, id: &str, terms: &[Term]) -> StoreResult<()> {
        tx.execute(
            "DELETE FROM dictionary_terms WHERE dictionary_id = ?1",
            params![id],
        )?;
        let mut insert = tx.prepare(
            "INSERT INTO dictionary_terms
                 (dictionary_id, position, term, reading, aliases, boost, category)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for (position, term) in terms.iter().enumerate() {
            let aliases =
                serde_json::to_string(&term.aliases).map_err(|e| StoreError::Sql(e.to_string()))?;
            insert.execute(params![
                id,
                i64::try_from(position).unwrap_or(i64::MAX),
                term.term,
                term.reading,
                aliases,
                term.boost.map(f64::from),
                term.category,
            ])?;
        }
        Ok(())
    }

    fn terms_in(tx: &Transaction<'_>, id: &str) -> StoreResult<Vec<Term>> {
        let mut statement = tx.prepare(
            "SELECT term, reading, aliases, boost, category FROM dictionary_terms
             WHERE dictionary_id = ?1 ORDER BY position",
        )?;
        let rows = statement.query_map(params![id], |r| {
            let aliases: String = r.get(2)?;
            Ok(Term {
                term: r.get(0)?,
                reading: r.get(1)?,
                aliases: serde_json::from_str(&aliases).unwrap_or_default(),
                #[allow(clippy::cast_possible_truncation)] // 保存した値は f32 の範囲
                boost: r.get::<_, Option<f64>>(3)?.map(|b| b as f32),
                category: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 設定と辞書を取り込む（すべて 1 つのトランザクション。1 つでも規則に合わなければ何も変えない）。
    ///
    /// - `settings` の値で置き換える。
    /// - 辞書は消さずに合わせる: 共通辞書は共通辞書へ、追加辞書は同じ名前の辞書へ（無ければ作る）。
    ///   同じ用語があれば別名を足し、読み・重みは今の値を保つ（無ければ取り込んだ値）。無い語は後ろへ。
    pub fn import(
        &mut self,
        settings: &[(&str, serde_json::Value)],
        dictionaries: &[ImportedDictionary],
    ) -> StoreResult<ImportSummary> {
        let mut summary = ImportSummary::default();
        let tx = self.conn.transaction()?;
        for (key, value) in settings {
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value.to_string()],
            )?;
        }
        for dictionary in dictionaries {
            let id = if dictionary.common {
                COMMON_DICTIONARY.to_owned()
            } else {
                let found: Option<String> = tx
                    .query_row(
                        "SELECT id FROM dictionaries WHERE name = ?1 AND common = 0",
                        params![dictionary.name],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(id) = found {
                    id
                } else {
                    Self::check_name(&tx, &dictionary.name, None)?;
                    let count: i64 =
                        tx.query_row("SELECT count(*) FROM dictionaries", [], |r| r.get(0))?;
                    if usize::try_from(count).unwrap_or(usize::MAX) >= MAX_DICTIONARIES {
                        return Err(StoreError::Invalid(tr!(
                            "store.createDictionary",
                            max_dictionaries = MAX_DICTIONARIES
                        )));
                    }
                    let mut id = new_id();
                    while Self::exists(&tx, &id)? {
                        id = new_id();
                    }
                    tx.execute(
                        "INSERT INTO dictionaries (id, name, common, seq)
                         VALUES (?1, ?2, 0, (SELECT coalesce(max(seq), 0) + 1 FROM dictionaries))",
                        params![id, dictionary.name],
                    )?;
                    summary.created_dictionaries += 1;
                    id
                }
            };
            let mut terms = Self::terms_in(&tx, &id)?;
            let mut changed = false;
            let mut positions = term_positions(&terms);
            for imported in &dictionary.terms {
                if let Some(&at) = positions.get(&imported.term) {
                    let existing = &mut terms[at];
                    let before = existing.clone();
                    for alias in &imported.aliases {
                        if !existing.aliases.contains(alias) {
                            existing.aliases.push(alias.clone());
                        }
                    }
                    if existing.reading.is_none() {
                        existing.reading.clone_from(&imported.reading);
                    }
                    if existing.boost.is_none() {
                        existing.boost = imported.boost;
                    }
                    if *existing != before {
                        summary.merged_terms += 1;
                        changed = true;
                    }
                } else {
                    positions.insert(imported.term.clone(), terms.len());
                    terms.push(imported.clone());
                    summary.added_terms += 1;
                    changed = true;
                }
            }
            if changed {
                check_terms(&terms).map_err(|e| match e {
                    StoreError::Invalid(m) => StoreError::Invalid(tr!(
                        "store.import",
                        dictionary = dictionary.name,
                        m = m
                    )),
                    e => e,
                })?;
                Self::write_terms(&tx, &id, &terms)?;
            }
        }
        tx.commit()?;
        Ok(summary)
    }

    /// 中身の概要。
    pub fn summary(&self) -> StoreResult<StoreSummary> {
        summary_of(&self.conn)
    }

    /// 書き出し用に、すべての辞書の語（共通辞書が先）。
    pub fn all_dictionaries(&self) -> StoreResult<Vec<(DictionaryInfo, Vec<Term>)>> {
        self.dictionaries()?
            .into_iter()
            .map(|info| {
                let terms = self.terms(&info.id)?;
                Ok((info, terms))
            })
            .collect()
    }
}

/// DB の中身の概要（復元で失われる範囲を知らせるため）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreSummary {
    /// 辞書の名前と語の数（共通辞書が先）。
    pub dictionaries: Vec<(String, usize)>,
    /// 設定の項目の数。
    pub settings: usize,
}

fn summary_of(conn: &Connection) -> StoreResult<StoreSummary> {
    let mut statement = conn.prepare(
        "SELECT d.name,
                (SELECT count(*) FROM dictionary_terms t WHERE t.dictionary_id = d.id)
         FROM dictionaries d ORDER BY d.common DESC, d.seq",
    )?;
    let dictionaries = statement
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                usize::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
            ))
        })?
        .collect::<Result<_, _>>()?;
    let settings: i64 = conn.query_row("SELECT count(*) FROM settings", [], |r| r.get(0))?;
    Ok(StoreSummary {
        dictionaries,
        settings: usize::try_from(settings).unwrap_or(0),
    })
}

/// DB ファイルの一貫した複製を `out` へ書く（`VACUUM INTO`。別の接続で読むので、アプリが
/// 使っている最中でも確定済みの内容だけが入る）。`out` が既にあれば失敗する。
pub fn backup_file(db: &Path, out: &Path) -> StoreResult<()> {
    let conn = Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| StoreError::Open(e.to_string()))?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.execute("VACUUM INTO ?1", params![out.to_string_lossy()])?;
    Ok(())
}

/// 複製したファイルを確かめる（SQLite として壊れていない・このアプリの版）。中身の概要を返す。
pub fn verify_file(path: &Path) -> StoreResult<StoreSummary> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|e| StoreError::Open(e.to_string()))?;
    let ok: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if ok != "ok" {
        return Err(StoreError::Corrupt(ok));
    }
    let version: u32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > SCHEMA_VERSION {
        return Err(StoreError::NewerSchema(version));
    }
    if version == 0 {
        return Err(StoreError::Corrupt(tr!("store.verifyFile").into()));
    }
    summary_of(&conn)
}

/// 取り込む辞書（共通辞書なら名前は使わない）。
#[derive(Debug, Clone)]
pub struct ImportedDictionary {
    pub name: String,
    pub common: bool,
    pub terms: Vec<Term>,
}

/// 取り込みの結果。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub created_dictionaries: usize,
    pub added_terms: usize,
    pub merged_terms: usize,
}

/// エンジンへ渡す 1 つの用語辞書（ライブラリの JSON 形式）。
///
/// `dictionaries` は優先する順（先のものが勝つ）。同じ用語は最初に現れたものだけを使う。
/// 語が無ければ `None`（辞書を渡さない）。
pub fn engine_dictionary_json(dictionaries: &[Vec<Term>]) -> Option<String> {
    #[derive(Serialize)]
    struct Entry<'a> {
        term: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        reading: Option<&'a str>,
        #[serde(skip_serializing_if = "<[String]>::is_empty")]
        aliases: &'a [String],
        #[serde(skip_serializing_if = "Option::is_none")]
        boost: Option<f32>,
    }
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for term in dictionaries.iter().flatten() {
        if seen.insert(term.term.as_str()) {
            entries.push(Entry {
                term: &term.term,
                reading: term.reading.as_deref(),
                aliases: &term.aliases,
                boost: term.boost,
            });
        }
    }
    if entries.is_empty() {
        return None;
    }
    serde_json::to_string(&entries).ok()
}

#[cfg(test)]
mod migration_tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("store-mig-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("app.db")
    }

    fn version(conn: &Connection) -> u32 {
        conn.query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap()
    }

    /// AT-025: アプリ更新で DB の版が上がるとき、移行前のバックアップを残し、失敗しても元の版のまま。
    #[test]
    fn 移行の前にバックアップを作り_失敗しても元のまま() {
        let db = temp("migrate");
        Store::open(&db)
            .unwrap()
            .set_setting("ui.theme", &"dark")
            .unwrap();

        // 失敗する移行: 元の版とデータのまま。
        let mut conn = Connection::open(&db).unwrap();
        assert!(
            migrate(
                &mut conn,
                SCHEMA_VERSION,
                &[
                    MIGRATIONS[0],
                    "ALTER TABLE settings ADD COLUMN a TEXT",
                    "BROKEN SQL"
                ]
            )
            .is_err()
        );
        assert_eq!(version(&conn), SCHEMA_VERSION);
        let backup = pre_migration_backup(&db, SCHEMA_VERSION);
        assert!(backup.exists(), "移行前のバックアップ");
        drop(conn);
        assert_eq!(
            Store::open(&db)
                .unwrap()
                .setting::<String>("ui.theme")
                .unwrap(),
            Some("dark".into())
        );

        // 成功する移行: 版が上がり、データは残り、バックアップは消さない。
        let mut conn = Connection::open(&db).unwrap();
        migrate(
            &mut conn,
            SCHEMA_VERSION,
            &[MIGRATIONS[0], "ALTER TABLE settings ADD COLUMN a TEXT"],
        )
        .unwrap();
        assert_eq!(version(&conn), SCHEMA_VERSION + 1);
        let theme: String = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'ui.theme'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(theme, "\"dark\"");
        assert!(backup.exists());
        let old = Connection::open(&backup).unwrap();
        assert_eq!(version(&old), SCHEMA_VERSION, "バックアップは移行前の版");
        drop((conn, old));

        // 新しい版の DB（アプリを戻した）は開かず、変えない。
        let newer = Connection::open(&db).unwrap();
        newer
            .pragma_update(None, "user_version", SCHEMA_VERSION + 5)
            .unwrap();
        drop(newer);
        let before = std::fs::read(&db).unwrap();
        assert!(matches!(Store::open(&db), Err(StoreError::NewerSchema(_))));
        assert_eq!(std::fs::read(&db).unwrap(), before);
        let _ = std::fs::remove_dir_all(db.parent().unwrap());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 版 1 の DB（カテゴリの列が無い）を開くと、移行前のバックアップを作って版 2 へ上げる。
    #[test]
    fn 版1のdbを移行して用語を残す() {
        let dir = std::env::temp_dir().join(format!("store-migrate-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.db");
        {
            let conn = Connection::open(&path).unwrap();
            let v1 = SCHEMA.replace("    category      TEXT,\n", "");
            conn.execute_batch(&v1).unwrap();
            conn.execute(
                "INSERT INTO dictionaries (id, name, common, seq) VALUES ('common', '共通辞書', 1, 0)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO dictionary_terms (dictionary_id, position, term, reading, aliases, boost)
                 VALUES ('common', 0, '落石', NULL, '[]', NULL)",
                [],
            )
            .unwrap();
            conn.pragma_update(None, "user_version", 1).unwrap();
        }
        let mut store = Store::open(&path).unwrap();
        assert!(pre_migration_backup(&path, 1).exists());
        let mut terms = store.terms(COMMON_DICTIONARY).unwrap();
        assert_eq!(terms[0].term, "落石");
        assert_eq!(terms[0].category, None);
        terms[0].category = Some("地名".into());
        store.set_terms(COMMON_DICTIONARY, &terms).unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.terms(COMMON_DICTIONARY).unwrap()[0]
                .category
                .as_deref(),
            Some("地名")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
