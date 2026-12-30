use messages::tr;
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
            Self::Load(m) => write!(f, "{}", tr!("asrError.asrError", m = m)),
            Self::Incompatible(m) => write!(f, "{}", tr!("asrError.asrError2", m = m)),
            Self::InvalidOptions(m) => write!(f, "{}", tr!("asrError.asrError3", m = m)),
            Self::Create(m) => write!(f, "{}", tr!("asrError.asrError4", m = m)),
            Self::Call {
                call,
                code,
                name,
                message,
            } => write!(
                f,
                "{}",
                tr!(
                    "asrError.asrError5",
                    call = call,
                    code = code,
                    unwrap_or = name.as_deref().unwrap_or("?"),
                    unwrap_or2 = message.as_deref().unwrap_or("")
                )
            ),
            Self::Stopped => write!(f, "{}", tr!("asrError.asrError6")),
            Self::Decode(m) => write!(f, "{}", tr!("asrError.asrError7", m = m)),
            Self::Backlog { samples } => write!(
                f,
                "{}",
                tr!(
                    "asrError.asrError8",
                    value = format_args!("{:.1}", *samples as f64 / crate::SAMPLE_RATE as f64)
                )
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
