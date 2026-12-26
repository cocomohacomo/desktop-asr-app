//! 文字編集（16.21.2, 16.24.3, 16.25）。
//!
//! どの操作も、結果が不変条件を満たさない場合は失敗を返し、入力文書を変更しない。

use std::collections::HashMap;
use std::sync::Arc;

use domain::position::{locate, locate_range};
use domain::text;
use domain::{
    DomainError, DomainResult, EditResult, ErrorKind, SegmentMarks, TextPosition, TextRange,
    TranscriptChar, TranscriptDocument,
};

/// キャレット位置へ文字列を挿入する。改行は除去し、挿入位置のSegmentへ所属させる。
///
/// 追加文字の時刻は未割り当て。話者は直前文字（先頭なら直後文字）の話者を継承する。
/// 既存の書記素と結合してしまう挿入は拒否する（ADR-0002 I-10, `Segment::new` が検証）。
pub fn insert(
    document: &TranscriptDocument,
    position: TextPosition,
    input: &str,
) -> DomainResult<EditResult> {
    let (index, segment) = locate(document, position)?;
    let stripped = text::strip_line_breaks(input);
    let clusters = text::graphemes(&stripped);
    if clusters.is_empty() {
        return Ok(EditResult {
            document: document.clone(),
            caret: Some(position),
        });
    }

    let inherited = segment.chars()[position.offset.saturating_sub(1)].speaker;
    let mut chars = segment.chars().to_vec();
    chars.splice(
        position.offset..position.offset,
        clusters
            .iter()
            .map(|g| TranscriptChar::new(*g).with_speaker(inherited)),
    );

    let mut segments = document.segments().to_vec();
    segments[index] = Arc::new(segment.with_chars(chars)?.mark_edited(true));
    let caret = TextPosition::new(position.segment, position.offset + clusters.len());
    Ok(EditResult {
        document: document.with_segments(segments)?,
        caret: Some(caret),
    })
}

/// 文字範囲を削除する。Segmentをまたいでもよい。
///
/// 削除文字の時刻・話者のみ除去し、空になったSegmentは削除する。隣接Segmentは自動統合しない。
/// 改段落の印は、範囲に含まれる段落の境目では外し、段落の先頭が消えたときは残りの先頭へ移す。
pub fn delete(document: &TranscriptDocument, range: TextRange) -> DomainResult<EditResult> {
    let (first, last) = locate_range(document, range)?;
    if range.start == range.end {
        return Ok(EditResult {
            document: document.clone(),
            caret: Some(range.start),
        });
    }

    let mut segments = document.segments().to_vec();
    let mut first_survives = false;
    let mut last_survives = false;
    for i in (first..=last).rev() {
        let segment = &document.segments()[i];
        let from = if i == first { range.start.offset } else { 0 };
        let to = if i == last {
            range.end.offset
        } else {
            segment.len()
        };
        let mut chars = segment.chars().to_vec();
        chars.drain(from..to);
        if chars.is_empty() {
            segments.remove(i);
            continue;
        }
        segments[i] = Arc::new(segment.with_chars(chars)?.mark_edited(true));
        first_survives |= i == first;
        last_survives |= i == last;
    }

    // 消した範囲のすぐ後ろのSegment。段落の境目ごと消したら前につながり、段落の頭が消えたら頭を継ぐ。
    let next = first + usize::from(first_survives);
    if (first != last && last_survives) || !first_survives {
        let paragraph = !first_survives && document.segments()[first].marks().paragraph;
        if let Some(segment) = segments.get_mut(next) {
            let marks = segment.marks();
            let wanted = paragraph || (!last_survives && marks.paragraph);
            if marks.paragraph != wanted {
                let marks = SegmentMarks {
                    paragraph: wanted,
                    ..marks.clone()
                };
                *segment = Arc::new(segment.as_ref().clone().with_marks(marks));
            }
        }
    }

    // 先頭Segmentが残れば削除開始位置、なければ末尾Segmentの先頭。どちらもなければ挿入先なし。
    let caret = if first_survives {
        Some(range.start)
    } else if last_survives {
        Some(TextPosition::new(range.end.segment, 0))
    } else {
        None
    };
    Ok(EditResult {
        document: document.with_segments(segments)?,
        caret,
    })
}

/// 範囲を文字列で置き換える（選択中の入力・貼り付け）。削除と挿入は一体で成功・失敗する。
///
/// 範囲内のSegmentがすべて空になるときは、入力を先頭のSegmentに残す（時間範囲はそのSegmentのもの）。
pub fn replace(
    document: &TranscriptDocument,
    range: TextRange,
    input: &str,
) -> DomainResult<EditResult> {
    if text::strip_line_breaks(input).is_empty() {
        return delete(document, range);
    }
    // 1 つのSegmentの中の置換は、全文を置き換えてもそのSegmentに残す（時間範囲はそのSegmentのもの）。
    // 先に入力を挿入してから元の範囲を消すので、Segmentが空になることはない。
    if range.start.segment == range.end.segment && range.start.offset < range.end.offset {
        let inserted = insert(document, range.start, input)?;
        let Some(after) = inserted.caret else {
            return Ok(inserted);
        };
        let shift = after.offset - range.start.offset;
        let old = TextRange::new(
            after,
            TextPosition::new(range.end.segment, range.end.offset + shift),
        );
        let deleted = delete(&inserted.document, old)?;
        return Ok(EditResult {
            document: deleted.document,
            caret: Some(after),
        });
    }
    let deleted = delete(document, range)?;
    if let Some(caret) = deleted.caret {
        return insert(&deleted.document, caret, input);
    }
    // 残る発話が無い: 先に入力を入れてから元の範囲を消すと、先頭のSegmentに入力だけが残る。
    let inserted = insert(document, range.start, input)?;
    let Some(after) = inserted.caret else {
        return Ok(inserted);
    };
    let rest = delete(&inserted.document, TextRange::new(after, range.end))?;
    Ok(EditResult {
        document: rest.document,
        caret: Some(after),
    })
}

/// 離れた発話の置換をまとめて適用する（「すべて置換」）。
///
/// [`replace`]・[`delete`] を文書全体へ 1 つずつ適用すると、操作のたびに全発話の索引を作り直すので、
/// 発話数 × 操作数の時間がかかる。1 つの操作は 1 つの発話しか変えないので、発話ごとに
/// その発話だけの文書へ適用し、最後に 1 回だけ全体へ戻す。結果は 1 つずつ適用したときと同じ。
#[derive(Debug)]
pub struct SegmentReplacements<'a> {
    document: &'a TranscriptDocument,
    /// 触れた発話（文書順の位置）と、その発話だけを持つ文書（本文が無くなれば発話は 0 個）。
    touched: HashMap<usize, TranscriptDocument>,
}

impl<'a> SegmentReplacements<'a> {
    pub fn new(document: &'a TranscriptDocument) -> Self {
        Self {
            document,
            touched: HashMap::new(),
        }
    }

    /// `range` を `input` で置き換える（`None` なら消す）。位置は、それまでの操作を適用した本文のもの。
    /// 1 つの発話の中の範囲だけを受け付ける。
    pub fn apply(&mut self, range: TextRange, input: Option<&str>) -> DomainResult<()> {
        if range.start.segment != range.end.segment {
            return Err(DomainError::new(
                ErrorKind::InvalidRange,
                "置換は発話の中の範囲で指定してください",
            ));
        }
        let id = range.start.segment;
        let Some(index) = self.document.index_of(id) else {
            return Err(DomainError::new(
                ErrorKind::UnknownSegment,
                format!("発話がありません: {id}"),
            ));
        };
        let edited = {
            let alone;
            let current = if let Some(touched) = self.touched.get(&index) {
                touched
            } else {
                alone = TranscriptDocument::new(
                    self.document.sample_rate(),
                    self.document.chunks_of(id),
                    vec![Arc::clone(&self.document.segments()[index])],
                    Vec::new(),
                )?;
                &alone
            };
            match input {
                Some(input) => replace(current, range, input)?,
                None => delete(current, range)?,
            }
        };
        self.touched.insert(index, edited.document);
        Ok(())
    }

    /// すべての操作を適用した文書。
    pub fn finish(self) -> DomainResult<TranscriptDocument> {
        let segments = self
            .document
            .segments()
            .iter()
            .enumerate()
            .flat_map(|(index, segment)| match self.touched.get(&index) {
                Some(edited) => edited.segments(),
                None => std::slice::from_ref(segment),
            })
            .cloned()
            .collect();
        self.document.with_segments(segments)
    }
}
