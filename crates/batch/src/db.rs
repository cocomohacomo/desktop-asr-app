//! Job の永続化（`batch.db`, 16.34.15）。
//!
//! 設定・辞書の DB（`store`）とは別のファイルにする: 設定のバックアップから戻しても
//! Job の状態が巻き戻らない（巻き戻ると完了済みを再処理しうる）ようにするため。

use std::path::Path;

use rand::Rng;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::identity::InputIdentity;
use crate::{BatchError, BatchResult, Job, JobState, Stage};

/// DB の形の版。新しい版の DB は開かない。
pub const SCHEMA_VERSION: u32 = 1;

const SCHEMA: &str = "
CREATE TABLE jobs (
    id             TEXT PRIMARY KEY NOT NULL,
    seq            INTEGER NOT NULL,
    input_path     TEXT NOT NULL,
    input_size     INTEGER NOT NULL,
    input_modified INTEGER NOT NULL,
    input_file_id  TEXT,
    fingerprint    TEXT NOT NULL,
    content_sha256 TEXT,
    output_dir     TEXT NOT NULL,
    state          TEXT NOT NULL,
    stage          TEXT,
    done           INTEGER NOT NULL DEFAULT 0,
    total          INTEGER NOT NULL DEFAULT 0,
    error          TEXT,
    attempts       INTEGER NOT NULL DEFAULT 0,
    staging_path   TEXT,
    output_path    TEXT,
    output_size    INTEGER,
    output_sha256  TEXT,
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL,
    staging_id     TEXT
);
CREATE TABLE meta (
    key   TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);
";

const COLUMNS: &str = "id, seq, input_path, input_size, input_modified, input_file_id, fingerprint, \
    content_sha256, output_dir, state, stage, done, total, error, attempts, staging_path, \
    output_path, output_size, output_sha256, created_at, updated_at, staging_id";

/// 登録する Job。
#[derive(Debug, Clone)]
pub struct NewJob {
    pub input: InputIdentity,
    pub output_dir: String,
}

/// Job の DB。
#[derive(Debug)]
pub struct JobDb {
    conn: Connection,
}

/// 一時成果物の印の列を足す。版は上げない: 列が増えるだけで、前の版のアプリもそのまま読み書きできる
/// （前の版が書いた一時成果物とは印が合わないので、消さない側になる）。
fn add_staging_id(conn: &mut Connection) -> BatchResult<()> {
    // 書き込みの権利を先に取り、同時に開いたほかの接続と二重に足さない。
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let present: bool = tx.query_row(
        "SELECT count(*) > 0 FROM pragma_table_info('jobs') WHERE name = 'staging_id'",
        [],
        |r| r.get(0),
    )?;
    if !present {
        tx.execute_batch("ALTER TABLE jobs ADD COLUMN staging_id TEXT;")?;
    }
    tx.commit()?;
    Ok(())
}

/// 大きさ・フレーム数を DB の整数にする。収まらない値は、別の値に化けさせず断る。
fn to_i64(v: u64) -> BatchResult<i64> {
    i64::try_from(v).map_err(|_| BatchError(format!("バッチの記録に書けない大きな値です: {v}")))
}

/// 負の数・知らない状態など、書いたはずのない値。
const BROKEN_VALUES: &str = "バッチの記録の値が壊れています。もう一度ファイルを追加してください。";

fn now() -> String {
    vdoc::now_iso8601()
}

fn read_job(row: &Row<'_>) -> rusqlite::Result<Job> {
    let state_text: String = row.get(9)?;
    let step_text: Option<String> = row.get(10)?;
    // 1 件の壊れた記録で一覧全体を失わないよう、その Job だけを再処理しない側（エラー）に倒す。
    let mut broken = false;
    let mut to_u64 = |v: i64| {
        u64::try_from(v).unwrap_or_else(|_| {
            broken = true;
            0
        })
    };
    let (size, done, total) = (
        to_u64(row.get(3)?),
        to_u64(row.get(11)?),
        to_u64(row.get(12)?),
    );
    let output_size = row.get::<_, Option<i64>>(17)?.map(&mut to_u64);
    let attempts = u32::try_from(row.get::<_, i64>(14)?).unwrap_or_else(|_| {
        broken = true;
        0
    });
    let error: Option<String> = row.get(13)?;
    let state = JobState::parse(&state_text).map(|state| match state {
        JobState::Publishing if error.is_some() => JobState::Unconfirmed,
        state => state,
    });
    let step = step_text.as_deref().map(Stage::parse);
    // 進捗が合計を超えることは誤りとしない: 合計は見積もりで、進捗は表示にしか使わない（表示側で抑える）。
    broken |= state.is_none() || step == Some(None);
    Ok(Job {
        id: row.get(0)?,
        seq: row.get(1)?,
        input: InputIdentity {
            path: row.get(2)?,
            size,
            modified_ms: row.get(4)?,
            file_id: row.get(5)?,
            fingerprint: row.get(6)?,
        },
        content_sha256: row.get(7)?,
        output_dir: row.get(8)?,
        // 読めない状態は再処理しない側（エラー）に倒す。
        state: state.filter(|_| !broken).unwrap_or(JobState::Failed),
        stage: step.flatten(),
        done,
        total,
        error: if broken {
            Some(BROKEN_VALUES.into())
        } else {
            error
        },
        attempts,
        staging_path: row.get(15)?,
        output_path: row.get(16)?,
        output_size,
        output_sha256: row.get(18)?,
        created_at: row.get(19)?,
        updated_at: row.get(20)?,
        staging_id: row.get(21)?,
    })
}

impl JobDb {
    /// 開く（無ければ作る）。壊れている・新しい版なら作り直さずにエラー。
    pub fn open(path: &Path) -> BatchResult<Self> {
        let conn = Connection::open(path)
            .map_err(|e| BatchError(format!("バッチの記録を開けません: {e}")))?;
        Self::init(conn)
    }

    /// メモリ上の DB（試験用）。
    pub fn open_in_memory() -> BatchResult<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> BatchResult<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
        // 状態の書き込みは確定した時点で失わない（電源断でも）。
        conn.execute_batch("PRAGMA synchronous = FULL;")?;
        let ok: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        if ok != "ok" {
            return Err(BatchError(format!("バッチの記録が壊れています: {ok}")));
        }
        let version: u32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(BatchError(format!(
                "バッチの記録が新しい版（{version}）のアプリで作られています。"
            )));
        }
        if version == 0 {
            let tx = conn.transaction()?;
            let tables: u32 = tx.query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table'",
                [],
                |r| r.get(0),
            )?;
            if tables > 0 {
                return Err(BatchError(
                    "バッチの記録が壊れています（版の記録が無いのに表があります）。".into(),
                ));
            }
            tx.execute_batch(SCHEMA)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        }
        add_staging_id(&mut conn)?;
        Ok(Self { conn })
    }

    /// 投入順の Job 一覧。
    pub fn jobs(&self) -> BatchResult<Vec<Job>> {
        let mut statement = self
            .conn
            .prepare(&format!("SELECT {COLUMNS} FROM jobs ORDER BY seq"))?;
        let rows = statement.query_map([], read_job)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// 次に処理する Job（投入順で最初の、待機・中断の Job）。
    ///
    /// アクターは手が空くたびに確かめるので、終わった Job まで読まない。
    pub fn next_runnable(&self) -> BatchResult<Option<Job>> {
        loop {
            let job = self
                .conn
                .prepare_cached(&format!(
                    "SELECT {COLUMNS} FROM jobs WHERE state IN ('{}', '{}') ORDER BY seq LIMIT 1",
                    JobState::Queued.as_str(),
                    JobState::Interrupted.as_str()
                ))?
                .query_row([], read_job)
                .optional()?;
            match job {
                // 記録の数値が壊れた Job で止まらないよう、エラーと記録して次へ進む。
                Some(job) if !job.state.runnable() => {
                    self.set_state(&job.id, JobState::Failed, job.error.as_deref())?;
                }
                job => return Ok(job),
            }
        }
    }

    pub fn job(&self, id: &str) -> BatchResult<Option<Job>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM jobs WHERE id = ?1"),
                params![id],
                read_job,
            )
            .optional()?)
    }

    /// 待機として登録する（まとめて 1 つのトランザクション）。
    pub fn enqueue(&mut self, jobs: &[NewJob]) -> BatchResult<Vec<String>> {
        let tx = self.conn.transaction()?;
        let mut seq: i64 =
            tx.query_row("SELECT coalesce(max(seq), 0) FROM jobs", [], |r| r.get(0))?;
        let at = now();
        let mut ids = Vec::new();
        for job in jobs {
            seq += 1;
            let id = new_id();
            tx.execute(
                "INSERT INTO jobs (id, seq, input_path, input_size, input_modified, input_file_id,
                     fingerprint, output_dir, state, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'queued', ?9, ?9)",
                params![
                    id,
                    seq,
                    job.input.path,
                    to_i64(job.input.size)?,
                    job.input.modified_ms,
                    job.input.file_id,
                    job.input.fingerprint,
                    job.output_dir,
                    at
                ],
            )?;
            ids.push(id);
        }
        tx.commit()?;
        Ok(ids)
    }

    fn update(&self, id: &str, sql: &str, values: &[&dyn rusqlite::ToSql]) -> BatchResult<()> {
        let mut all: Vec<&dyn rusqlite::ToSql> = values.to_vec();
        let at = now();
        all.push(&at);
        all.push(&id);
        let n = values.len();
        let changed = self.conn.execute(
            &format!(
                "UPDATE jobs SET {sql}, updated_at = ?{} WHERE id = ?{}",
                n + 1,
                n + 2
            ),
            all.as_slice(),
        )?;
        if changed == 0 {
            return Err(BatchError("そのバッチの Job はありません。".into()));
        }
        Ok(())
    }

    /// 実行を始める（回数を数え、前回の結果を消す）。
    pub fn start(&self, id: &str) -> BatchResult<()> {
        self.update(
            id,
            "state = 'running', stage = 'checking', done = 0, total = 0, error = NULL,
             attempts = attempts + 1, staging_path = NULL, output_path = NULL,
             output_size = NULL, output_sha256 = NULL",
            &[],
        )
    }

    /// 入力の内容全体の SHA-256 を記録する。
    pub fn set_content_sha256(&self, id: &str, sha: &str) -> BatchResult<()> {
        self.update(id, "content_sha256 = ?1", &[&sha])
    }

    /// 段階と実測の進捗。
    pub fn progress(&self, id: &str, stage: Stage, done: u64, total: u64) -> BatchResult<()> {
        self.update(
            id,
            "stage = ?1, done = ?2, total = ?3",
            &[&stage.as_str(), &to_i64(done)?, &to_i64(total)?],
        )
    }

    /// 一時成果物の場所（検証前。異常終了後に消すため先に記録する）。
    pub fn set_staging(&self, id: &str, staging: &str) -> BatchResult<()> {
        self.update(
            id,
            "stage = 'saving', staging_path = ?1, staging_id = NULL",
            &[&staging],
        )
    }

    /// 一時成果物を書き終えた。後で消すときに自分のものと確かめられるよう、ファイルの印を記録する。
    pub fn own_staging(&self, id: &str, staging: &Path) -> BatchResult<()> {
        self.update(id, "staging_id = ?1", &[&crate::identity::stamp(staging)])
    }

    /// 検証済みの成果物を公開する予定（公開先・大きさ・SHA-256）を記録する。
    pub fn begin_publish(&self, id: &str, target: &str, size: u64, sha: &str) -> BatchResult<()> {
        self.update(
            id,
            "state = 'publishing', error = NULL, output_path = ?1, output_size = ?2,
             output_sha256 = ?3",
            &[&target, &to_i64(size)?, &sha],
        )
    }

    /// 公開先の名前を変える（既にあるファイルを避けた）。
    pub fn retarget(&self, id: &str, target: &str) -> BatchResult<()> {
        self.update(id, "output_path = ?1", &[&target])
    }

    /// 公開した（完了）。`note` は利用者に知らせること（残したファイルなど）。
    pub fn complete(&self, id: &str, note: Option<&str>) -> BatchResult<()> {
        self.update(
            id,
            "state = 'completed', stage = NULL, staging_path = NULL, done = total, error = ?1",
            &[&note],
        )
    }

    /// 公開し終えたことを確かめられない。成果物・一時成果物の記録は、続きを行えるよう残す。
    pub fn mark_unconfirmed(&self, id: &str, error: &str) -> BatchResult<()> {
        self.update(
            id,
            "state = 'publishing', error = ?1, stage = NULL",
            &[&error],
        )
    }

    /// 公開の続きを待つ列に入れる（成果物の記録は残す。[`Job::resumes_publish`]）。
    pub fn queue_publish(&self, id: &str) -> BatchResult<()> {
        self.update(id, "state = 'queued', error = NULL, stage = NULL", &[])
    }

    /// 公開の続きを始める。
    pub fn resume_publish(&self, id: &str) -> BatchResult<()> {
        self.update(
            id,
            "state = 'publishing', error = NULL, stage = 'saving'",
            &[],
        )
    }

    /// 状態を変える（エラー・中断・取り消し・再指定待ち・待機）。成果物の記録は消す。
    pub fn set_state(&self, id: &str, state: JobState, error: Option<&str>) -> BatchResult<()> {
        debug_assert!(!matches!(
            state,
            JobState::Completed | JobState::Publishing | JobState::Unconfirmed | JobState::Running
        ));
        self.update(
            id,
            "state = ?1, error = ?2, stage = NULL, staging_path = NULL, output_path = NULL,
             output_size = NULL, output_sha256 = NULL",
            &[&state.as_str(), &error],
        )
    }

    /// 完了の記録はあるが成果物が無い・違う（完了扱いにしない。成果物の記録は残す）。
    pub fn mark_output_lost(&self, id: &str, error: &str) -> BatchResult<()> {
        self.update(id, "state = 'failed', error = ?1, stage = NULL", &[&error])
    }

    /// 入力を別の場所のファイルに差し替える（同じ内容と確かめた後）。
    pub fn relocate(&self, id: &str, input: &InputIdentity) -> BatchResult<()> {
        self.update(
            id,
            "input_path = ?1, input_size = ?2, input_modified = ?3, input_file_id = ?4,
             fingerprint = ?5",
            &[
                &input.path,
                &to_i64(input.size)?,
                &input.modified_ms,
                &input.file_id,
                &input.fingerprint,
            ],
        )
    }

    /// 一覧から外す（成果物・入力は消さない）。
    pub fn remove(&self, id: &str) -> BatchResult<()> {
        self.conn
            .execute("DELETE FROM jobs WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn meta(&self, key: &str) -> BatchResult<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> BatchResult<()> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}

fn new_id() -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::rng();
    let tail: String = (0..12)
        .map(|_| char::from(CHARS[rng.random_range(0..CHARS.len())]))
        .collect();
    format!("job-{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(path: &str, size: u64) -> NewJob {
        NewJob {
            input: InputIdentity {
                path: path.into(),
                size,
                modified_ms: 0,
                file_id: None,
                fingerprint: "f".into(),
            },
            output_dir: "/out".into(),
        }
    }

    /// 前の版が作った DB には列を足すだけで、版も記録も変えない。
    #[test]
    fn a_database_without_the_staging_mark_is_kept_and_extended() {
        let path = std::env::temp_dir().join(format!("batch-old-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let id = JobDb::open(&path)
            .unwrap()
            .enqueue(&[job("a.wav", 1)])
            .unwrap();
        let old = Connection::open(&path).unwrap();
        old.execute_batch("ALTER TABLE jobs DROP COLUMN staging_id;")
            .unwrap();
        drop(old);
        for _ in 0..2 {
            let db = JobDb::open(&path).unwrap();
            let jobs = db.jobs().unwrap();
            assert_eq!((&jobs[0].id, &jobs[0].staging_id), (&id[0], &None));
            let version: u32 = db
                .conn
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .unwrap();
            assert_eq!(version, 1);
        }
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn sizes_that_do_not_fit_the_database_are_refused() {
        let mut db = JobDb::open_in_memory().unwrap();
        db.enqueue(&[job("a.wav", i64::MAX as u64)]).unwrap();
        assert_eq!(db.jobs().unwrap()[0].input.size, i64::MAX as u64);
        assert!(db.enqueue(&[job("b.wav", i64::MAX as u64 + 1)]).is_err());
        assert_eq!(db.jobs().unwrap().len(), 1, "一部だけ入れない");
    }

    #[test]
    fn a_broken_value_fails_only_its_own_job() {
        for broken in [
            "input_size = -1",
            "done = -1",
            "total = -1",
            "output_size = -1",
            "attempts = -1",
            "attempts = 4294967296",
            "stage = 'unknown'",
        ] {
            let mut db = JobDb::open_in_memory().unwrap();
            db.enqueue(&[job("a.wav", 1), job("b.wav", 2)]).unwrap();
            db.conn
                .execute(
                    &format!("UPDATE jobs SET {broken} WHERE input_path = 'a.wav'"),
                    [],
                )
                .unwrap();
            let jobs = db.jobs().unwrap();
            assert_eq!(jobs[0].state, JobState::Failed, "{broken}");
            assert_eq!(jobs[0].error.as_deref(), Some(BROKEN_VALUES));
            assert_eq!(jobs[1].state, JobState::Queued);
            assert_eq!(jobs[1].input.size, 2);
            // 壊れた Job に止められず、次の Job へ進む。
            assert_eq!(db.next_runnable().unwrap().unwrap().id, jobs[1].id);
        }
    }

    #[test]
    fn an_unknown_state_is_explained_and_an_overshot_estimate_is_not_an_error() {
        let mut db = JobDb::open_in_memory().unwrap();
        let ids = db.enqueue(&[job("a.wav", 1), job("b.wav", 2)]).unwrap();
        db.conn
            .execute(
                "UPDATE jobs SET state = 'unknown' WHERE input_path = 'a.wav'",
                [],
            )
            .unwrap();
        db.start(&ids[1]).unwrap();
        db.progress(&ids[1], Stage::Recognizing, 11, 10).unwrap();
        let jobs = db.jobs().unwrap();
        assert_eq!(jobs[0].state, JobState::Failed);
        assert_eq!(jobs[0].error.as_deref(), Some(BROKEN_VALUES));
        assert_eq!(jobs[1].state, JobState::Running);
        assert_eq!(jobs[1].error, None);
    }
}
