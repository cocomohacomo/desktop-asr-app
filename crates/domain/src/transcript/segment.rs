//! 確定Segmentと本文の文字。

use messages::tr;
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
    /// この文字から新しい段落にする（時刻が無く発話を分けられない所の改段落, ADR-0002 I-15）。
    /// 発話の先頭の文字では持たず、[`SegmentMarks::paragraph`] にする。
    pub paragraph: bool,
}

impl TranscriptChar {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            alignment: None,
            speaker: None,
            paragraph: false,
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

    #[must_use]
    pub fn with_paragraph(mut self, paragraph: bool) -> Self {
        self.paragraph = paragraph;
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

/// 見出し・メモの上限（文字数）。
pub const MAX_HEADING_CHARS: usize = 120;
pub const MAX_NOTE_CHARS: usize = 2000;

/// 発話に付ける校正の印（確認済み・見出し・メモ）。本文・時刻・話者には関わらない。
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct SegmentMarks {
    /// 校正で確認した。
    pub reviewed: bool,
    /// この発話の前に置く見出し（議題の区切りなど。改行なし）。
    pub heading: Option<String>,
    /// 発話に付けるメモ（要調査など。改行あり）。
    pub note: Option<String>,
    /// 前の発話と話者が同じでも、この発話から新しい段落にする（Enter で区切った所）。
    pub paragraph: bool,
}

impl SegmentMarks {
    /// 前後の空白を除き、空なら無しにする。見出しの改行・長すぎる値は拒否する。
    pub fn normalized(self) -> DomainResult<Self> {
        let clean = |v: Option<String>| v.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        let heading = clean(self.heading);
        let note = clean(self.note);
        if let Some(h) = &heading {
            if h.chars().any(text::is_line_break) {
                return fail(ErrorKind::InvalidMark, tr!("domainSegment.normalized"));
            }
            if h.chars().count() > MAX_HEADING_CHARS {
                return fail(
                    ErrorKind::InvalidMark,
                    tr!(
                        "domainSegment.normalized2",
                        max_heading_chars = MAX_HEADING_CHARS
                    ),
                );
            }
        }
        if note
            .as_ref()
            .is_some_and(|n| n.chars().count() > MAX_NOTE_CHARS)
        {
            return fail(
                ErrorKind::InvalidMark,
                tr!("domainSegment.normalized3", max_note_chars = MAX_NOTE_CHARS),
            );
        }
        Ok(Self {
            reviewed: self.reviewed,
            heading,
            note,
            paragraph: self.paragraph,
        })
    }

    /// 印が何も無い。
    pub fn is_empty(&self) -> bool {
        !self.reviewed && self.heading.is_none() && self.note.is_none() && !self.paragraph
    }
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
    marks: SegmentMarks,
}

impl Segment {
    pub fn new(
        id: SegmentId,
        range: SampleRange,
        mut chars: Vec<TranscriptChar>,
        precision: TimePrecision,
        language: Option<String>,
    ) -> DomainResult<Self> {
        if chars.is_empty() {
            return fail(ErrorKind::SegmentEmpty, tr!("domainSegment.segmentNew"));
        }
        if chars.iter().any(|c| c.text.is_empty()) {
            return fail(ErrorKind::SegmentEmpty, tr!("domainSegment.segmentNew2"));
        }
        if chars
            .iter()
            .any(|c| c.text.chars().any(text::is_line_break))
        {
            return fail(
                ErrorKind::SegmentContainsLineBreak,
                tr!("domainSegment.segmentNew3"),
            );
        }
        let texts: Vec<&str> = chars.iter().map(|c| c.text.as_str()).collect();
        let Some(text) = text::join_stable(&texts) else {
            return fail(
                ErrorKind::GraphemeBoundary,
                tr!("domainSegment.segmentNew4"),
            );
        };
        // 先頭の文字の印は、発話の印にそろえる（同じ区切りを 2 通りに持たない）。
        let marks = SegmentMarks {
            paragraph: std::mem::take(&mut chars[0].paragraph),
            ..SegmentMarks::default()
        };
        Ok(Self {
            id,
            range,
            precision,
            chars,
            language,
            text,
            edited: false,
            marks,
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

    /// 編集済みの印を外したSegment（分けた発話のうち、利用者が直していない側）。
    #[must_use]
    pub fn unmark_edited(mut self) -> Self {
        self.edited = false;
        self
    }

    /// 確認済み・見出し・メモ。
    pub fn marks(&self) -> &SegmentMarks {
        &self.marks
    }

    /// 印を差し替えたSegment（本文・時刻・話者は保つ）。
    #[must_use]
    pub fn with_marks(mut self, marks: SegmentMarks) -> Self {
        self.marks = marks;
        self
    }

    /// 発話の途中で新しい段落が始まる位置（書記素、昇順。先頭は [`SegmentMarks::paragraph`]）。
    pub fn paragraph_starts(&self) -> Vec<usize> {
        (0..self.chars.len())
            .filter(|&i| self.chars[i].paragraph)
            .collect()
    }

    /// 発話の途中の段落の始まりを `starts` に差し替えたSegment（本文・時刻・話者・印は保つ）。
    /// 発話の中（先頭と末尾を除く）でない位置は無視する。
    #[must_use]
    pub fn with_paragraph_starts(mut self, starts: &[usize]) -> Self {
        for (i, c) in self.chars.iter_mut().enumerate().skip(1) {
            c.paragraph = starts.contains(&i);
        }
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
    /// 段落の印のある文字が先頭になれば、発話の段落の印にする。
    pub fn with_chars(&self, chars: Vec<TranscriptChar>) -> DomainResult<Self> {
        Self::new(
            self.id,
            self.range,
            chars,
            self.precision,
            self.language.clone(),
        )
        .map(|s| {
            let marks = SegmentMarks {
                paragraph: self.marks.paragraph || s.marks.paragraph,
                ..self.marks.clone()
            };
            s.mark_edited(self.edited).with_marks(marks)
        })
    }
}

impl fmt::Debug for Segment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Segment {} {} {:?}", self.id, self.range, self.text)
    }
}
