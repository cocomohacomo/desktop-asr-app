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
    /// ASR が追いつかず有界キューの上限に達した。音声の欠落後に誤った認識を続けない。
    Backpressure,
    /// 音声ファイルの読み込み失敗。
    Decode(String),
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
            Self::Backpressure => write!(
                f,
                "音声認識が処理に追いつかず、供給上限に達しました。録音側の保存処理は継続しています。録音停止後に保存状態を確認し、再認識してください。"
            ),
            Self::Decode(m) => write!(f, "音声を読み込めません: {m}"),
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
