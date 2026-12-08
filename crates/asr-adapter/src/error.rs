use std::fmt;

/// Adapter の失敗。ライブラリのエラーコード（`ASR_ERR_*`）があれば保持する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AsrError {
    /// ライブラリを読み込めない、または必要な関数がない。
    Load(String),
    /// 版・構造体の大きさが合わない。
    Incompatible(String),
    /// 設定が不正（オプション文字列に使えない文字など）。
    InvalidOptions(String),
    /// エンジンを作れない。
    Create(String),
    /// ライブラリ呼び出しの失敗。
    Call {
        call: &'static str,
        code: i32,
        name: Option<String>,
        message: Option<String>,
    },
    /// エンジンのスレッドが止まっている（停止済み、または異常終了）。
    Stopped,
    /// 音声ファイルの読み込み失敗。
    Decode(String),
    /// 認識が追いつかず、未処理の音声が上限に達したため受け取らなかった（16 kHz のサンプル数）。
    Backlog { samples: u64 },
}

impl fmt::Display for AsrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(m) => write!(f, "ASRライブラリを読み込めません: {m}"),
            Self::Incompatible(m) => write!(f, "ASRライブラリの版が合いません: {m}"),
            Self::InvalidOptions(m) => write!(f, "ASRの設定が不正です: {m}"),
            Self::Create(m) => write!(f, "ASRエンジンを作れません: {m}"),
            Self::Call {
                call,
                code,
                name,
                message,
            } => write!(
                f,
                "{call} が失敗しました（{code} {}）: {}",
                name.as_deref().unwrap_or("?"),
                message.as_deref().unwrap_or("")
            ),
            Self::Stopped => write!(f, "ASRエンジンは停止しています"),
            Self::Decode(m) => write!(f, "音声を読み込めません: {m}"),
            Self::Backlog { samples } => write!(
                f,
                "認識が追いついていないため {:.1} 秒分の音声を認識に渡せませんでした",
                *samples as f64 / crate::SAMPLE_RATE as f64
            ),
        }
    }
}

impl std::error::Error for AsrError {}

impl AsrError {
    /// ライブラリのエラーコード（`ASR_ERR_*`、負の値）。呼び出しの失敗でなければ `None`。
    pub fn code(&self) -> Option<i32> {
        match self {
            Self::Call { code, .. } => Some(*code),
            _ => None,
        }
    }

    /// 「今はできない」（声紋ストアを別のプログラムが書き込み中など）。時間を置けば成功しうる。
    pub fn is_busy(&self) -> bool {
        self.code() == Some(crate::sys::ERR_BUSY)
    }
}

pub type Result<T> = std::result::Result<T, AsrError>;
