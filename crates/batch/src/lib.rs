//! バッチ文字起こしの Job 管理（基本仕様 3.2・16.15〜16.17・16.32・16.33・16.34.15・16.35.6,
//! ADR-0006）。
//!
//! - [`JobDb`] は Job の状態を PC ローカルの SQLite（アプリ管理領域の `batch.db`）に永続化する。
//!   状態の書き込みは 1 つずつトランザクションで行う（途中で落ちても前の状態か次の状態のどちらか）。
//! - [`identity`] は入力ファイルの同一性（パス・大きさ・更新日時・OS のファイル識別・内容の指紋）。
//! - [`publish()`] は 成果物（.vdoc）を一時ファイルとして作って検証してから、既存のファイルを
//!   上書きせずに公開し、その後で Job を完了にする。
//! - [`recover()`] は 起動時に Job の状態と成果物を照合して、完了・再実行待ちを冪等に再構成する。
//!
//! 認識そのもの（エンジン・文書の組み立て）はこのクレートの外（`app-core`）で行う。

use messages::tr;

mod db;
pub mod identity;
pub mod publish;
pub mod recover;
mod staging;

pub use db::{JobDb, NewJob};
pub use identity::{IdentityCheck, InputIdentity};
pub use publish::{Fault, PublishOutcome, Published, new_stage_path, publish, stage_path};
pub use recover::{RecoveryReport, Resumed, recover, resume};
pub use staging::{Discarded, discard_staging};

/// バッチの失敗（利用者に見せる文言）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchError(pub String);

impl std::fmt::Display for BatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BatchError {}

impl From<rusqlite::Error> for BatchError {
    fn from(e: rusqlite::Error) -> Self {
        Self(tr!("batch.batchErrorFrom", e = e))
    }
}

pub type BatchResult<T> = Result<T, BatchError>;

/// Job の状態（16.32: 進捗率とは独立に持つ）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JobState {
    /// 待機。
    Queued,
    /// 処理中（認識・保存）。
    Running,
    /// 成果物を検証済みで、公開の途中（公開先の名前と SHA-256 を記録済み）。
    Publishing,
    /// 検証済みの成果物はあるが、公開し終えたことを確かめられない（出力先の入出力の失敗など）。
    /// 成果物・一時成果物と、その場所・SHA-256 の記録を残す。次の起動と「再試行」で公開の続きを行う。
    Unconfirmed,
    /// 成果物を公開して完了（再処理・上書きしない）。
    Completed,
    /// エラー（利用者が再試行できる）。
    Failed,
    /// 中断（終了・異常終了・一時停止）。次は先頭から再実行する。
    Interrupted,
    /// 取り消し。
    Cancelled,
    /// 入力ファイルが無い・変わった（再指定待ち）。
    NeedsInput,
}

impl JobState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            // `Unconfirmed` は、エラーの説明を付けた `publishing` として記録する。これを知らない前の版の
            // アプリも、公開の途中として起動時に続きを行う（記録を消す「再試行」はできない）。
            Self::Publishing | Self::Unconfirmed => "publishing",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Interrupted => "interrupted",
            Self::Cancelled => "cancelled",
            Self::NeedsInput => "needsInput",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "queued" => Self::Queued,
            "running" => Self::Running,
            "publishing" => Self::Publishing,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "interrupted" => Self::Interrupted,
            "cancelled" => Self::Cancelled,
            "needsInput" => Self::NeedsInput,
            _ => return None,
        })
    }

    /// 次に実行してよい（待機・中断）。
    pub fn runnable(self) -> bool {
        matches!(self, Self::Queued | Self::Interrupted)
    }

    /// 終わった（もう動かない。利用者の操作でだけ変わる）。
    pub fn finished(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Unconfirmed | Self::Failed | Self::Cancelled | Self::NeedsInput
        )
    }
}

/// 処理段階（16.32: 表示名と意味を統一する）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    /// 入力の確認（同一性・内容の SHA-256）。
    Checking,
    /// 音声認識（音声の読み込み・前処理を含む）。
    Recognizing,
    /// 結果の保存・検証・公開。
    Saving,
}

impl Stage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Checking => "checking",
            Self::Recognizing => "recognizing",
            Self::Saving => "saving",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "checking" => Self::Checking,
            "recognizing" => Self::Recognizing,
            "saving" => Self::Saving,
            _ => return None,
        })
    }
}

/// 永続化された Job（16.16・16.34.15 の項目）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: String,
    /// 投入順。
    pub seq: i64,
    pub input: InputIdentity,
    /// 入力の内容全体の SHA-256（処理を始めたときに記録。再指定の照合に使う）。
    pub content_sha256: Option<String>,
    pub output_dir: String,
    pub state: JobState,
    pub stage: Option<Stage>,
    /// 実測した進捗（音声のフレーム）。`total` が 0 なら不定。
    pub done: u64,
    pub total: u64,
    pub error: Option<String>,
    /// 実行した回数（再試行で増える）。
    pub attempts: u32,
    /// 検証前・公開前の一時成果物。
    pub staging_path: Option<String>,
    /// 書き終えた一時成果物の印（消す前に、自分のものと確かめる）。
    pub staging_id: Option<String>,
    /// 公開先（公開の途中は予定、完了後は公開したファイル）。
    pub output_path: Option<String>,
    pub output_size: Option<u64>,
    pub output_sha256: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl Job {
    /// 認識からではなく、検証済みの成果物の公開の続きから始める待機中の Job か。
    /// （ふつうに待機へ戻すときは、成果物の記録を消す。）
    pub fn resumes_publish(&self) -> bool {
        self.state == JobState::Queued && self.output_sha256.is_some()
    }

    /// 表示名（入力ファイルの名前）。
    pub fn input_name(&self) -> String {
        std::path::Path::new(&self.input.path)
            .file_name()
            .map_or_else(
                || self.input.path.clone(),
                |n| n.to_string_lossy().into_owned(),
            )
    }
}

/// ファイルの SHA-256（小文字 16 進）と大きさ。
pub fn file_sha256(path: &std::path::Path) -> std::io::Result<(String, u64)> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        hasher.update(&buffer[..n]);
    }
    Ok((hex(&hasher.finalize()), size))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}
