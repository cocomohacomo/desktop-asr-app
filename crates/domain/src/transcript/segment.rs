//! 確定Segmentと本文の文字。

use std::fmt;

use crate::error::{DomainResult, ErrorKind, fail};
use crate::ids::{SegmentId, SpeakerId};
use crate::text;
use crate::timeline::{SamplePosition, SampleRange};

/// ASR由来の文字単位時刻（`char_times`）。Final で取得できた場合に限り保持する（16.19.5）。
/// 終了位置はライブラリが提供する場合のみ持ち、推測で補わない。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CharAlignment {
    pub start: SamplePosition,
    pub end: Option<SamplePosition>,
}

impl CharAlignment {
    pub fn at(start: u64) -> Self {
        Self {
            start: SamplePosition(start),
            end: None,
        }
    }
}

/// 本文の1文字（Unicode書記素クラスタ1つ）。
/// 時刻と話者は文字ごとの任意属性で、`None` は「未割り当て」（推測で埋めない）。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TranscriptChar {
    /// 書記素クラスタ1つ分の元のコードポイント列（正規化しない）。
    pub text: String,
    pub alignment: Option<CharAlignment>,
    pub speaker: Option<SpeakerId>,
}

impl TranscriptChar {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            alignment: None,
            speaker: None,
        }
    }

    #[must_use]
    pub fn with_alignment(mut self, alignment: Option<CharAlignment>) -> Self {
        self.alignment = alignment;
        self
    }

    #[must_use]
    pub fn with_speaker(mut self, speaker: Option<SpeakerId>) -> Self {
        self.speaker = speaker;
        self
    }
}

/// 同じ話者属性が連続する文字範囲（speaker span）。Segmentの文字列から導出する値。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SpeakerSpan {
    /// Segment内の開始書記素オフセット。
    pub start: usize,
    /// 書記素数（1以上）。
    pub len: usize,
    /// 話者。`None` は未割り当て。
    pub speaker: Option<SpeakerId>,
}

impl SpeakerSpan {
    pub fn end(&self) -> usize {
        self.start + self.len
    }
}

/// Segment時間範囲の精度区分（16.31, 16.36.1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TimePrecision {
    /// Segment固有の時間情報に基づく範囲。
    #[default]
    Segment,
    /// 生成元Chunkの範囲を代替採用した範囲（Chunk精度）。
    ChunkFallback,
}

/// 確定Segment。文字起こし・発話・話者情報の単位。
///
/// 不変条件: 有効な時間範囲を持つ（型で保証）／1文字以上／改行を含まない／書記素クラスタ列として安定。
/// Chunk関連付け（1件以上）は [`crate::TranscriptDocument`] が検証する。
#[derive(Clone, PartialEq, Eq)]
pub struct Segment {
    id: SegmentId,
    range: SampleRange,
    precision: TimePrecision,
    chars: Vec<TranscriptChar>,
    language: Option<String>,
    text: String,
    edited: bool,
}

impl Segment {
    pub fn new(
        id: SegmentId,
        range: SampleRange,
        chars: Vec<TranscriptChar>,
        precision: TimePrecision,
        language: Option<String>,
    ) -> DomainResult<Self> {
        if chars.is_empty() {
            return fail(ErrorKind::SegmentEmpty, "空の発話は確定できません。");
        }
        if chars.iter().any(|c| c.text.is_empty()) {
            return fail(ErrorKind::SegmentEmpty, "空の文字は保持できません。");
        }
        if chars
            .iter()
            .any(|c| c.text.chars().any(text::is_line_break))
        {
            return fail(
                ErrorKind::SegmentContainsLineBreak,
                "発話内に改行文字は保持できません。",
            );
        }
        let texts: Vec<&str> = chars.iter().map(|c| c.text.as_str()).collect();
        if !text::is_stable_sequence(&texts) {
            return fail(
                ErrorKind::GraphemeBoundary,
                "書記素クラスタの境界が崩れる文字列は確定できません（結合文字等が隣接文字と結合します）。",
            );
        }
        let text = texts.concat();
        Ok(Self {
            id,
            range,
            precision,
            chars,
            language,
            text,
            edited: false,
        })
    }

    /// テキストから、全文字に同じ話者を設定したSegmentを作る（文字時刻なし）。
    pub fn from_text(
        id: SegmentId,
        range: SampleRange,
        text_value: &str,
        speaker: Option<SpeakerId>,
        precision: TimePrecision,
        language: Option<String>,
    ) -> DomainResult<Self> {
        let chars = text::graphemes(text_value)
            .into_iter()
            .map(|g| TranscriptChar::new(g).with_speaker(speaker))
            .collect();
        Self::new(id, range, chars, precision, language)
    }

    pub fn id(&self) -> SegmentId {
        self.id
    }

    /// 時間範囲だけを変えたSegment（本文・文字時刻・話者・編集済みの印は保つ）。
    #[must_use]
    pub fn with_range(&self, range: SampleRange) -> Self {
        Self {
            range,
            ..self.clone()
        }
    }

    /// 原本音声上の時間範囲。時間不明のSegmentは存在しない。
    pub fn range(&self) -> SampleRange {
        self.range
    }

    pub fn precision(&self) -> TimePrecision {
        self.precision
    }

    /// 本文（書記素クラスタ単位）。
    pub fn chars(&self) -> &[TranscriptChar] {
        &self.chars
    }

    /// 認識言語（例: "ja"）。不明なら `None`。
    pub fn language(&self) -> Option<&str> {
        self.language.as_deref()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// ユーザーが本文を編集したSegmentか。後着のASR結果で上書きしない（16.37.2）。
    pub fn is_edited(&self) -> bool {
        self.edited
    }

    /// 編集済みの印を付けたSegment。
    #[must_use]
    pub fn mark_edited(mut self, edited: bool) -> Self {
        self.edited = self.edited || edited;
        self
    }

    /// 書記素クラスタ数。
    pub fn len(&self) -> usize {
        self.chars.len()
    }

    /// 常に false（空のSegmentは作れない）。
    pub fn is_empty(&self) -> bool {
        false
    }

    /// 同じ話者属性の連続範囲（speaker span）。
    pub fn speaker_spans(&self) -> Vec<SpeakerSpan> {
        let mut spans: Vec<SpeakerSpan> = Vec::new();
        for (i, c) in self.chars.iter().enumerate() {
            match spans.last_mut() {
                Some(last) if last.speaker == c.speaker => last.len += 1,
                _ => spans.push(SpeakerSpan {
                    start: i,
                    len: 1,
                    speaker: c.speaker,
                }),
            }
        }
        spans
    }

    /// 文字だけを差し替えたSegment（ID・範囲・精度・言語・編集済みの印は維持）。
    pub fn with_chars(&self, chars: Vec<TranscriptChar>) -> DomainResult<Self> {
        Self::new(
            self.id,
            self.range,
            chars,
            self.precision,
            self.language.clone(),
        )
        .map(|s| s.mark_edited(self.edited))
    }
}

impl fmt::Debug for Segment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Segment {} {} {:?}", self.id, self.range, self.text)
    }
}
