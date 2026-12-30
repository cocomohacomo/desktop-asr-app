//! 文書（domain）と .vdoc の JSON の相互変換。読み込み側は ID・参照・範囲をすべて検査する。

use messages::tr;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use domain::{
    CharAlignment, Chunk, ChunkId, Id16, LineageKind, LineageRecord, SamplePosition, SampleRange,
    SampleRate, Segment, SegmentId, SegmentMarks, SpeakerId, TimePrecision, TranscriptChar,
    TranscriptDocument, text,
};

use crate::Speaker;
use crate::error::{VdocErrorKind, VdocResult, fail};
use crate::limits::Limits;
use crate::model::{
    AlignmentDto, AlignmentFile, CharTimeDto, ChunkDto, ChunksFile, LineageDto, LineageFile,
    LineageKindDto, PrecisionDto, SegmentDto, SpanDto, SpeakerDto, SpeakersFile, TranscriptFile,
};

/// 文書の JSON 一式。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DocumentFiles {
    pub chunks: ChunksFile,
    pub transcript: TranscriptFile,
    pub alignment: AlignmentFile,
    pub speakers: SpeakersFile,
    pub lineage: LineageFile,
}

fn lineage_kind(kind: LineageKind) -> LineageKindDto {
    match kind {
        LineageKind::SegmentSplit => LineageKindDto::SegmentSplit,
        LineageKind::SegmentMerge => LineageKindDto::SegmentMerge,
        LineageKind::ChunkMerge => LineageKindDto::ChunkMerge,
        LineageKind::ReRecognition => LineageKindDto::ReRecognition,
    }
}

// 文書 → JSON（最上位の `extra` は呼び出し側が戻す）。大きな文書で全部の写しを同時に持たないよう、
// ファイルごとに作る。

pub(crate) fn chunks_file(document: &TranscriptDocument) -> ChunksFile {
    ChunksFile {
        chunks: document
            .chunks()
            .iter()
            .map(|c| ChunkDto {
                id: c.id.to_string(),
                start: c.range.start().0,
                end: c.range.end().0,
            })
            .collect(),
        extra: serde_json::Map::new(),
    }
}

fn segment_dto(s: &Segment) -> SegmentDto {
    SegmentDto {
        id: s.id().to_string(),
        start: s.range().start().0,
        end: s.range().end().0,
        precision: match s.precision() {
            TimePrecision::Segment => PrecisionDto::Segment,
            TimePrecision::ChunkFallback => PrecisionDto::Chunk,
        },
        language: s.language().map(str::to_owned),
        edited: s.is_edited(),
        text: s.text().to_owned(),
        speakers: s
            .speaker_spans()
            .into_iter()
            .map(|span| SpanDto {
                from: span.start,
                len: span.len,
                speaker: span.speaker.map(|sp| sp.to_string()),
            })
            .collect(),
        reviewed: s.marks().reviewed,
        heading: s.marks().heading.clone(),
        note: s.marks().note.clone(),
        paragraph: s.marks().paragraph,
        paragraph_starts: s.paragraph_starts(),
    }
}

pub(crate) fn transcript_file(document: &TranscriptDocument) -> TranscriptFile {
    TranscriptFile {
        segments: document.segments().iter().map(|s| segment_dto(s)).collect(),
        extra: serde_json::Map::new(),
    }
}

/// 発話の文字時刻（1 つも無ければ `None`）。
fn alignment_dto(s: &Segment) -> Option<AlignmentDto> {
    let chars: Vec<CharTimeDto> = s
        .chars()
        .iter()
        .enumerate()
        .filter_map(|(index, c)| {
            c.alignment.map(|a| CharTimeDto {
                index,
                start: a.start.0,
                end: a.end.map(|e| e.0),
            })
        })
        .collect();
    (!chars.is_empty()).then(|| AlignmentDto {
        segment_id: s.id().to_string(),
        chars,
    })
}

pub(crate) fn alignment_file(document: &TranscriptDocument) -> AlignmentFile {
    AlignmentFile {
        segments: document
            .segments()
            .iter()
            .filter_map(|s| alignment_dto(s))
            .collect(),
        extra: serde_json::Map::new(),
    }
}

pub(crate) fn speakers_file(speakers: &[Speaker]) -> SpeakersFile {
    SpeakersFile {
        speakers: speakers
            .iter()
            .map(|s| SpeakerDto {
                id: s.id.to_string(),
                name: s.name.clone(),
                role: s.role.clone(),
            })
            .collect(),
        extra: serde_json::Map::new(),
    }
}

pub(crate) fn lineage_file(document: &TranscriptDocument) -> LineageFile {
    LineageFile {
        records: document
            .lineage()
            .iter()
            .map(|r| LineageDto {
                kind: lineage_kind(r.kind),
                source_ids: r.source_ids.iter().map(ToString::to_string).collect(),
                result_ids: r.result_ids.iter().map(ToString::to_string).collect(),
            })
            .collect(),
        extra: serde_json::Map::new(),
    }
}

/// 保存すると同じ JSON になる文書か（保存したファイルの検証）。発話は 1 つずつ比べる。
pub(crate) fn same_files(
    (a, a_speakers): (&TranscriptDocument, &[Speaker]),
    (b, b_speakers): (&TranscriptDocument, &[Speaker]),
) -> bool {
    a.segments().len() == b.segments().len()
        && a.segments()
            .iter()
            .zip(b.segments())
            .all(|(a, b)| segment_dto(a) == segment_dto(b) && alignment_dto(a) == alignment_dto(b))
        && chunks_file(a) == chunks_file(b)
        && speakers_file(a_speakers) == speakers_file(b_speakers)
        && lineage_file(a) == lineage_file(b)
}

fn reference<T>(message: impl Into<String>) -> VdocResult<T> {
    fail(VdocErrorKind::Reference, message)
}

fn id(value: &str, what: &str) -> VdocResult<Id16> {
    Id16::parse(value).map_or_else(
        || {
            reference(tr!(
                "vdocConvert.id",
                what = what,
                value = format_args!("{:?}", value)
            ))
        },
        Ok,
    )
}

/// 時刻（サンプル位置）と通し番号の上限。画面へ渡す数（JavaScript の `number`）で誤差なく表せる最大値で、
/// 48 kHz で約 5,900 年。これより大きい値は壊れたファイルにしか無く、開くと画面へ渡せない。
pub(crate) const MAX_NUMBER: u64 = (1 << 53) - 1;

fn range(start: u64, end: u64, what: &str, id: &str) -> VdocResult<SampleRange> {
    let valid = SampleRange::new(start, end).filter(|_| end <= MAX_NUMBER);
    valid.map_or_else(
        || {
            reference(tr!(
                "vdocConvert.range",
                what = what,
                id = id,
                start = start,
                end = end
            ))
        },
        Ok,
    )
}

fn check_count(len: usize, limits: &Limits, what: &str) -> VdocResult<()> {
    if len > limits.max_array_items {
        return fail(
            VdocErrorKind::Unsafe,
            tr!("vdocConvert.checkCount", what = what, len = len),
        );
    }
    Ok(())
}

fn speakers_of(file: SpeakersFile) -> VdocResult<Vec<Speaker>> {
    let mut seen = HashSet::new();
    file.speakers
        .into_iter()
        .map(|s| {
            let id = SpeakerId(id(&s.id, tr!("vdocConvert.speakersOf"))?);
            if !seen.insert(id) {
                return reference(tr!("vdocConvert.speakersOf2", id = s.id));
            }
            Ok(Speaker {
                id,
                name: s.name,
                role: s.role,
            })
        })
        .collect()
}

fn segment_of(
    dto: &SegmentDto,
    times: Option<&[CharTimeDto]>,
    speakers: &HashSet<SpeakerId>,
) -> VdocResult<Segment> {
    let segment_id = SegmentId(id(&dto.id, "Segment")?);
    let graphemes = text::graphemes(&dto.text);
    let mut chars: Vec<TranscriptChar> =
        graphemes.iter().map(|g| TranscriptChar::new(*g)).collect();

    // 話者: 先頭から隙間なく全文字を覆う。
    let mut next = 0;
    for span in &dto.speakers {
        // 壊れたファイルの大きな値で桁あふれしないよう、終わりの位置は 1 か所で求める。
        let Some(end) = span
            .from
            .checked_add(span.len)
            .filter(|end| span.from == next && span.len > 0 && *end <= chars.len())
        else {
            return reference(tr!("vdocConvert.segmentOf", id = dto.id));
        };
        let speaker = match &span.speaker {
            None => None,
            Some(value) => {
                let speaker = SpeakerId(id(value, tr!("vdocConvert.speakersOf"))?);
                if !speakers.contains(&speaker) {
                    return reference(tr!("vdocConvert.segmentOf2", id = dto.id, value = value));
                }
                Some(speaker)
            }
        };
        for c in &mut chars[span.from..end] {
            c.speaker = speaker;
        }
        next = end;
    }
    if next != chars.len() {
        return reference(tr!("vdocConvert.segmentOf3", id = dto.id));
    }

    if let Some(times) = times {
        let mut seen = HashSet::new();
        for t in times {
            let end = t.end.unwrap_or(t.start);
            if t.index >= chars.len() || !seen.insert(t.index) || end < t.start || end > MAX_NUMBER
            {
                return reference(tr!("vdocConvert.segmentOf4", id = dto.id));
            }
            chars[t.index].alignment = Some(CharAlignment {
                start: SamplePosition(t.start),
                end: t.end.map(SamplePosition),
            });
        }
    }

    let segment = Segment::new(
        segment_id,
        range(dto.start, dto.end, "Segment", &dto.id)?,
        chars,
        match dto.precision {
            PrecisionDto::Segment => TimePrecision::Segment,
            PrecisionDto::Chunk => TimePrecision::ChunkFallback,
        },
        dto.language.clone(),
    )
    .or_else(|e| reference(format!("Segment {}: {}", dto.id, e.message)))?;
    // 印は読めた範囲だけ使う（壊れた見出し・メモは捨てても本文は開ける）。
    let marks = SegmentMarks {
        reviewed: dto.reviewed,
        heading: dto.heading.clone(),
        note: dto.note.clone(),
        paragraph: dto.paragraph,
    }
    .normalized()
    .unwrap_or(SegmentMarks {
        reviewed: dto.reviewed,
        paragraph: dto.paragraph,
        ..SegmentMarks::default()
    });
    Ok(segment
        .mark_edited(dto.edited)
        .with_marks(marks)
        .with_paragraph_starts(&dto.paragraph_starts))
}

/// JSON → 文書。参照と範囲が整っていなければ拒否する。
/// 大きな文書で JSON の形と文書を丸ごと同時に持たないよう、変換した発話から順に手放す。
pub(crate) fn from_files(
    files: DocumentFiles,
    sample_rate: u32,
    audio_frames: Option<u64>,
    limits: &Limits,
) -> VdocResult<(TranscriptDocument, Vec<Speaker>)> {
    let Some(rate) = SampleRate::new(sample_rate) else {
        return reference(tr!("vdocConvert.fromFiles"));
    };

    // 変換し終えたものから手放す。
    let DocumentFiles {
        chunks: chunks_file,
        transcript: transcript_file,
        alignment: alignment_file,
        speakers: speakers_file,
        lineage: lineage_file,
    } = files;

    check_count(chunks_file.chunks.len(), limits, "Chunk")?;
    check_count(transcript_file.segments.len(), limits, "Segment")?;
    check_count(
        alignment_file.segments.len(),
        limits,
        tr!("vdocConvert.fromFiles2"),
    )?;
    check_count(
        speakers_file.speakers.len(),
        limits,
        tr!("vdocConvert.speakersOf"),
    )?;
    check_count(
        lineage_file.records.len(),
        limits,
        tr!("vdocConvert.fromFiles3"),
    )?;

    let speakers = speakers_of(speakers_file)?;
    let speaker_ids: HashSet<SpeakerId> = speakers.iter().map(|s| s.id).collect();

    let mut chunks = Vec::with_capacity(chunks_file.chunks.len());
    let mut expected_chunk_ids = Vec::with_capacity(chunks_file.chunks.len());
    for c in chunks_file.chunks {
        crate::progress::check()?;
        let chunk_id = ChunkId(id(&c.id, "Chunk")?);
        let chunk = Chunk {
            id: chunk_id,
            range: range(c.start, c.end, "Chunk", &c.id)?,
        };
        if audio_frames.is_some_and(|frames| c.end > frames) {
            return reference(tr!("vdocConvert.fromFiles4", id = c.id));
        }
        expected_chunk_ids.push(chunk_id);
        chunks.push(chunk);
    }

    let mut times: HashMap<String, Vec<CharTimeDto>> =
        HashMap::with_capacity(alignment_file.segments.len());
    for t in alignment_file.segments {
        crate::progress::check()?;
        match times.entry(t.segment_id) {
            Entry::Vacant(slot) => {
                slot.insert(t.chars);
            }
            Entry::Occupied(slot) => {
                return reference(tr!("vdocConvert.fromFiles5", key = slot.key()));
            }
        }
    }

    let mut segments = Vec::with_capacity(transcript_file.segments.len());
    for dto in transcript_file.segments {
        crate::progress::check()?;
        let segment = segment_of(&dto, times.remove(&dto.id).as_deref(), &speaker_ids)?;
        segments.push(Arc::new(segment));
    }
    if let Some(orphan) = times.keys().next() {
        return reference(tr!("vdocConvert.fromFiles6", orphan = orphan));
    }

    let mut lineage = Vec::with_capacity(lineage_file.records.len());
    for r in lineage_file.records {
        crate::progress::check()?;
        let ids = |values: Vec<String>| -> VdocResult<Vec<Id16>> {
            values
                .iter()
                .map(|v| id(v, tr!("vdocConvert.fromFiles3")))
                .collect()
        };
        lineage.push(Arc::new(LineageRecord {
            kind: match r.kind {
                LineageKindDto::SegmentSplit => LineageKind::SegmentSplit,
                LineageKindDto::SegmentMerge => LineageKind::SegmentMerge,
                LineageKindDto::ChunkMerge => LineageKind::ChunkMerge,
                LineageKindDto::ReRecognition => LineageKind::ReRecognition,
            },
            source_ids: ids(r.source_ids)?,
            result_ids: ids(r.result_ids)?,
        }));
    }

    crate::progress::check()?;
    let document = TranscriptDocument::new(rate, chunks, segments, lineage)
        .or_else(|e| reference(e.message))?;
    // 保存した順のまま（Chunk は開始順で保存している）。
    if document
        .chunks()
        .iter()
        .map(|chunk| chunk.id)
        .ne(expected_chunk_ids)
    {
        return reference(tr!("vdocConvert.fromFiles7"));
    }
    Ok((document, speakers))
}
