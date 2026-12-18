//! ドメイン操作の失敗理由。

use std::fmt;

/// 失敗の種類。UIへの拒否理由コード（docs/ui-state-contract.md §6）へ対応づける。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// 空のSegmentは確定できない。
    SegmentEmpty,
    /// Segment内に改行文字は保持できない。
    SegmentContainsLineBreak,
    /// 時間範囲が交差するChunkがないSegment（16.30）。
    SegmentWithoutChunk,
    /// 書記素クラスタの境界が崩れる（16.25）。
    GraphemeBoundary,
    /// IDの重複。
    DuplicateId,
    /// Chunkの範囲が重なっている。
    ChunksOverlap,
    UnknownSegment,
    UnknownChunk,
    InvalidPosition,
    InvalidRange,
    /// 入力文字の所属先Segmentがない（ADR-0002 I-1）。
    NoTargetSegment,
    /// Segmentの先頭・末尾での分割（16.22 #14）。
    SplitAtEdge,
    /// 分割位置の音声時刻を決定できない（ADR-0002 I-2）。
    SplitTimeUndetermined,
    /// 隣接していないSegmentの結合（16.22 #13）。
    MergeNotAdjacent,
    /// 結合対象が2つ未満。
    MergeTooFew,
    /// 隣接していないChunkの結合（ADR-0002 I-7）。
    ChunksNotAdjacent,
    /// 境界を動かせる隣の発話がない（同じChunk内で時間順に続く発話のみ, W1-3）。
    SegmentsNotAdjacent,
    /// 動かした先の時刻が発話の範囲・文字時刻と矛盾する（W1-3）。
    NoValidTime,
    /// 未確定編集の対象外への移動・編集（16.22.1）。
    PendingEdit,
    /// 変更対象が別の操作で変わっている（16.29.4）。
    StaleRevision,
    NothingToUndo,
    NothingToRedo,
    /// 見出し・メモが規則に合わない（改行・長さ）。
    InvalidMark,
}

impl ErrorKind {
    /// UIへ返す拒否理由コード（docs/ui-state-contract.md §6）。
    /// 文書の不変条件違反は `InvariantViolation` にまとめる。
    pub fn contract_code(self) -> &'static str {
        match self {
            Self::NoTargetSegment => "NoTargetSegment",
            Self::SplitAtEdge => "SplitAtEdge",
            Self::SplitTimeUndetermined => "SplitTimeUndetermined",
            Self::MergeNotAdjacent => "MergeNotAdjacent",
            Self::ChunksNotAdjacent => "ChunksNotAdjacent",
            Self::SegmentsNotAdjacent => "SegmentsNotAdjacent",
            Self::NoValidTime => "NoValidTime",
            Self::GraphemeBoundary => "GraphemeBoundary",
            Self::PendingEdit => "PendingEdit",
            Self::StaleRevision => "StaleRevision",
            Self::InvalidMark => "InvalidSetting",
            Self::SegmentEmpty
            | Self::SegmentContainsLineBreak
            | Self::SegmentWithoutChunk
            | Self::DuplicateId
            | Self::ChunksOverlap
            | Self::UnknownSegment
            | Self::UnknownChunk
            | Self::InvalidPosition
            | Self::InvalidRange
            | Self::MergeTooFew
            | Self::NothingToUndo
            | Self::NothingToRedo => "InvariantViolation",
        }
    }
}

/// ドメイン操作の失敗。操作は不正状態を確定させず、失敗を値として返す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainError {
    pub kind: ErrorKind,
    /// 利用者向け説明の素材。
    pub message: String,
}

impl DomainError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for DomainError {}

pub type DomainResult<T> = Result<T, DomainError>;

/// `Err(DomainError::new(kind, message))` の省略形。
pub(crate) fn fail<T>(kind: ErrorKind, message: impl Into<String>) -> DomainResult<T> {
    Err(DomainError::new(kind, message))
}
