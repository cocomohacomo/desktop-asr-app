//! 文字編集（16.21.2, 16.24.3, 16.25）。
//!
//! どの操作も、結果が不変条件を満たさない場合は失敗を返し、入力文書を変更しない。

use messages::tr;
use std::collections::HashMap;
use std::sync::Arc;

use domain::position::{locate, locate_range};
use domain::text;
use domain::{
    DomainError, DomainResult, EditResult, ErrorKind, Segment, SegmentMarks, TextPosition,
    TextRange, TranscriptChar, TranscriptDocument,
};

/// キャレット位置へ文字列を挿入する。挿入位置のSegmentへ所属させる。
///
/// 改行は本文に残さず、2 行目からの各行の先頭に段落の印を付ける（空の行は段落にしない, 16.21.1）。
/// 追加文字の時刻は未割り当て。話者は直前文字（先頭なら直後文字）の話者を継承する。
/// 段落の先頭への挿入は、その段落の先頭になる（印を受け継ぐ）。
/// 既存の書記素と結合してしまう挿入は拒否する（ADR-0002 I-10, `Segment::new` が検証）。
pub fn insert(
    document: &TranscriptDocument,
    position: TextPosition,
    input: &str,
) -> DomainResult<EditResult> {
    let (index, segment) = locate(document, position)?;
    let lines = text::lines(input);
    if lines.is_empty() {
        return Ok(EditResult {
            document: document.clone(),
            caret: Some(position),
        });
    }

    let mut chars = segment.chars().to_vec();
    let inherited = chars[position.offset.saturating_sub(1)].speaker;
    let head = chars
        .get_mut(position.offset)
        .is_some_and(|c| std::mem::take(&mut c.paragraph));
    // 行の境目で書記素がつながらないよう、行ごとに分ける。
    let added: Vec<TranscriptChar> = lines
        .iter()
        .enumerate()
        .flat_map(|(line, content)| {
            text::graphemes(content)
                .into_iter()
                .enumerate()
                .map(move |(i, g)| {
                    TranscriptChar::new(g)
                        .with_speaker(inherited)
                        .with_paragraph(i == 0 && (line > 0 || head))
                })
        })
        .collect();
    let caret = TextPosition::new(position.segment, position.offset + added.len());
    chars.splice(position.offset..position.offset, added);

    let mut segments = document.segments().to_vec();
    segments[index] = Arc::new(segment.with_chars(chars)?.mark_edited(true));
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

    // 範囲の先頭が段落の始まりなら、その段落は残りの次の文字から始まる。
    let start = &document.segments()[first];
    let head = if range.start.offset == 0 {
        start.marks().paragraph
    } else {
        start
            .chars()
            .get(range.start.offset)
            .is_some_and(|c| c.paragraph)
    };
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
        let survives_end = i == last && to < segment.len();
        if survives_end && first == last && from > 0 {
            chars[from].paragraph |= head;
        }
        // 前の発話から続けて消したときの頭: 範囲の途中の境目は外れ、範囲の終わりの境目は残る。
        let joined = (survives_end && first != last)
            .then(|| head || (to > 0 && segment.chars()[to].paragraph));
        let mut kept = segment.with_chars(chars)?.mark_edited(true);
        if let Some(paragraph) = joined {
            kept = with_paragraph(kept, paragraph);
        }
        segments[i] = Arc::new(kept);
        first_survives |= i == first;
        last_survives |= survives_end;
    }

    // 範囲の後ろの文字が次のSegmentにあるとき、段落の頭を継ぐ。
    if head && !last_survives {
        let next = first + usize::from(first_survives);
        if let Some(segment) = segments.get_mut(next) {
            if !segment.marks().paragraph {
                *segment = Arc::new(with_paragraph(segment.as_ref().clone(), true));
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

fn with_paragraph(segment: Segment, paragraph: bool) -> Segment {
    let marks = SegmentMarks {
        paragraph,
        ..segment.marks().clone()
    };
    segment.with_marks(marks)
}

/// 範囲を文字列で置き換える（選択中の入力・貼り付け）。削除と挿入は一体で成功・失敗する。
///
/// 範囲内のSegmentがすべて空になるときは、入力を先頭のSegmentに残す（時間範囲はそのSegmentのもの）。
pub fn replace(
    document: &TranscriptDocument,
    range: TextRange,
    input: &str,
) -> DomainResult<EditResult> {
    if text::lines(input).is_empty() {
        return delete(document, range);
    }
    let (first, last) = locate_range(document, range)?;
    let one = first == last;
    // 範囲が発話の途中の段落の頭から始まるなら、入力がその段落の頭になる。
    let heads = document.segments()[first]
        .chars()
        .get(range.start.offset)
        .is_some_and(|c| c.paragraph);
    // 1 つのSegmentの中の置換は、全文を置き換えてもそのSegmentに残す（時間範囲はそのSegmentのもの）。
    // 先に入力を挿入してから元の範囲を消すので、Segmentが空になることはない。
    if (one && range.start.offset < range.end.offset) || (!one && heads) {
        let inserted = insert(document, range.start, input)?;
        let Some(after) = inserted.caret else {
            return Ok(inserted);
        };
        let shift = if one {
            after.offset - range.start.offset
        } else {
            0
        };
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
                tr!("editingTextEdit.apply"),
            ));
        }
        let id = range.start.segment;
        let Some(index) = self.document.index_of(id) else {
            return Err(DomainError::new(
                ErrorKind::UnknownSegment,
                tr!("editingTextEdit.apply2", id = id),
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
