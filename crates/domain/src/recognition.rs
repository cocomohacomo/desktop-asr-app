//! 3チャンク再認識コンテキスト（16.2, 16.19.6）。
//!
//! 短区間の拡張・既存境界の再構成・再認識結果による置換は P3-02 で実装する。

use crate::timeline::SampleRange;

/// 再認識コンテキストの前後の要素。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextSlot {
    /// 音声を持たない空要素（Null Chunk）。再生・デコード・ASR入力の対象にしない。
    Null,
    /// 音声範囲を持つ要素。
    Audio(SampleRange),
}

impl ContextSlot {
    pub fn has_audio(&self) -> bool {
        matches!(self, Self::Audio(_))
    }
}

/// 再認識の「前・対象・後」3区間。保存済みの物理Chunk構造とは区別する認識コンテキスト。
/// 対象区間は必ず音声を持つ。前後は対象と隙間なく接し、音声がない側は `Null`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecognitionWindow {
    before: ContextSlot,
    target: SampleRange,
    after: ContextSlot,
}

impl RecognitionWindow {
    /// 前後が対象区間に接していなければ `None`。
    pub fn new(before: ContextSlot, target: SampleRange, after: ContextSlot) -> Option<Self> {
        if let ContextSlot::Audio(b) = before {
            if b.end() != target.start() {
                return None;
            }
        }
        if let ContextSlot::Audio(a) = after {
            if a.start() != target.end() {
                return None;
            }
        }
        Some(Self {
            before,
            target,
            after,
        })
    }

    pub fn before(&self) -> ContextSlot {
        self.before
    }

    pub fn target(&self) -> SampleRange {
        self.target
    }

    pub fn after(&self) -> ContextSlot {
        self.after
    }

    /// ASRへ入力する音声範囲（Null要素は含まない）。
    pub fn input_range(&self) -> SampleRange {
        let start = match self.before {
            ContextSlot::Audio(b) => b.start(),
            ContextSlot::Null => self.target.start(),
        };
        let end = match self.after {
            ContextSlot::Audio(a) => a.end(),
            ContextSlot::Null => self.target.end(),
        };
        SampleRange::from_positions(start, end).expect("対象区間を含むため有効")
    }
}
