//! 時間軸（基本仕様16.3, 16.19.7, 16.35.2）。
//!
//! 音声位置の正本は原本音声上の整数サンプル位置。秒・表示時刻は派生値であり、システム時計に依存しない。

use std::fmt;
use std::num::NonZeroU32;
use std::time::Duration;

/// 原本音声上の整数サンプル位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct SamplePosition(pub u64);

impl fmt::Display for SamplePosition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "@{}", self.0)
    }
}

/// 半開区間 `[start, end)` のサンプル範囲。`start < end` を必須とし、空・時間不明の範囲は表現できない。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SampleRange {
    start: SamplePosition,
    end: SamplePosition,
}

impl SampleRange {
    /// `start < end` でなければ `None`。
    pub fn new(start: u64, end: u64) -> Option<Self> {
        Self::from_positions(SamplePosition(start), SamplePosition(end))
    }

    pub fn from_positions(start: SamplePosition, end: SamplePosition) -> Option<Self> {
        (start < end).then_some(Self { start, end })
    }

    pub fn start(&self) -> SamplePosition {
        self.start
    }

    pub fn end(&self) -> SamplePosition {
        self.end
    }

    pub fn len(&self) -> u64 {
        self.end.0 - self.start.0
    }

    /// 常に false（空の範囲は作れない）。clippy の `len_without_is_empty` 対応。
    pub fn is_empty(&self) -> bool {
        false
    }

    /// 重なり（交差）があるか。端点が接するだけの区間は交差しない。
    pub fn intersects(&self, other: &Self) -> bool {
        self.start < other.end && other.start < self.end
    }

    pub fn contains(&self, position: SamplePosition) -> bool {
        self.start <= position && position < self.end
    }

    /// 両区間を含む最小区間（最小開始〜最大終了）。
    #[must_use]
    pub fn hull(&self, other: &Self) -> Self {
        Self {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

impl fmt::Display for SampleRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}, {})", self.start.0, self.end.0)
    }
}

/// サンプルレート（Hz）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SampleRate(NonZeroU32);

impl SampleRate {
    /// 0 なら `None`。
    pub fn new(hertz: u32) -> Option<Self> {
        NonZeroU32::new(hertz).map(Self)
    }

    pub fn hertz(&self) -> u32 {
        self.0.get()
    }

    /// サンプル位置を経過時間へ変換する（表示・入出力用の派生値）。ナノ秒未満は切り捨て。
    pub fn to_elapsed(&self, position: SamplePosition) -> Duration {
        let hz = u128::from(self.hertz());
        let nanos = u128::from(position.0) * 1_000_000_000 / hz;
        let secs = u64::try_from(nanos / 1_000_000_000).expect("経過時間が範囲外です");
        let sub = u32::try_from(nanos % 1_000_000_000).expect("1秒未満のナノ秒は u32 に収まる");
        Duration::new(secs, sub)
    }

    /// 経過時間から、その時刻を含むサンプル位置を返す（切り捨て）。
    pub fn from_elapsed(&self, elapsed: Duration) -> SamplePosition {
        let samples = elapsed.as_nanos() * u128::from(self.hertz()) / 1_000_000_000;
        SamplePosition(u64::try_from(samples).expect("サンプル位置が範囲外です"))
    }
}

impl fmt::Display for SampleRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} Hz", self.hertz())
    }
}
