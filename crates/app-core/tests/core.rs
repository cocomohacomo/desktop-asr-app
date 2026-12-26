//! コマンド処理・差分・コアアクター。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use app_core::projection::apply_patch;
use app_core::{Core, CoreHandle, SpeakerEntry};
use contract::{
    AssignSpeakerTarget, Command, CommandResult, CoreEvent, DocumentView, Id16, RejectCode, TextOp,
    TextPos, TextSpan,
};
use domain::testing::{SequentialIdSource, aligned, chunk, doc, s, sp, standard};

fn core() -> Core {
    let speakers = vec![
        SpeakerEntry {
            id: sp('a'),
            name: "A".into(),
            role: None,
        },
        SpeakerEntry {
            id: sp('b'),
            name: "B".into(),
            role: None,
        },
    ];
    Core::new(
        standard(),
        speakers,
        Box::new(SequentialIdSource::default()),
    )
}

fn sid(n: u32) -> Id16 {
    Id16(s(n).to_string())
}

fn pos(n: u32, offset: u32) -> TextPos {
    TextPos {
        segment_id: sid(n),
        offset,
    }
}

fn span(from: (u32, u32), to: (u32, u32)) -> TextSpan {
    TextSpan {
        start: pos(from.0, from.1),
        end: pos(to.0, to.1),
    }
}

fn insert(n: u32, offset: u32, text: &str) -> TextOp {
    TextOp::Insert {
        at: pos(n, offset),
        text: text.into(),
    }
}

fn texts(view: &DocumentView) -> String {
    view.segments
        .iter()
        .map(|s| s.text.as_str())
        .collect::<Vec<_>>()
        .join("|")
}

fn code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Accepted => None,
        CommandResult::Rejected { code, .. } => Some(*code),
    }
}

/// UI側の手元の状態を、イベントから組み立て直す（UIの適用手順の模擬）。
fn replay(mut view: DocumentView, events: &[CoreEvent]) -> DocumentView {
    for event in events {
        match event {
            CoreEvent::DocumentSnapshot { document } => view = document.clone(),
            CoreEvent::DocumentPatch { patch } => {
                view = apply_patch(&view, patch).expect("版が連続し、差分を適用できる");
            }
            _ => {}
        }
    }
    view
}

#[test]
fn 射影はchunkとsegmentの多対多関連と話者spanを含む() {
    let core = core();
    let view = core.view();
    assert_eq!(view.doc_revision, 1);
    assert_eq!(texts(view), "こんにちは|今日は|晴れです");
    assert_eq!(view.segments[1].chunk_ids.len(), 2); // Segment 2 は Chunk 1, 2 にまたがる
    assert_eq!(
        view.segments[0].speaker_spans[0].speaker_id,
        Some(Id16(sp('a').to_string()))
    );
    assert_eq!(view.speakers.len(), 2);
    assert!(!view.segments[0].edit_protected);
}

#[test]
fn 本文編集の確定は1つの差分とundo単位になる() {
    let mut core = core();
    let before = core.view().clone();
    let (result, events) = core.execute(&Command::CommitSegmentEdit {
        base_doc_revision: 1,
        ops: vec![insert(2, 3, "も"), insert(2, 4, "快晴")],
    });
    assert_eq!(result, CommandResult::Accepted);
    let CoreEvent::DocumentPatch { patch } = &events[0] else {
        panic!("差分が届く")
    };
    assert_eq!(patch.segment_blocks.len(), 1);
    assert_eq!(patch.segment_blocks[0].remove_ids, [sid(2)]);
    assert!(patch.chunk_block.is_none());
    assert!(
        matches!(&events[1], CoreEvent::UndoStateChanged { can_undo: true, undo_label: Some(l), .. } if l == "本文編集")
    );

    let replayed = replay(before, &events);
    assert_eq!(&replayed, core.view());
    assert_eq!(texts(&replayed), "こんにちは|今日はも快晴|晴れです");
    assert!(replayed.segments[1].edit_protected);

    let (undo, events) = core.execute(&Command::Undo);
    assert_eq!(undo, CommandResult::Accepted);
    let replayed = replay(replayed, &events);
    assert_eq!(texts(&replayed), "こんにちは|今日は|晴れです");
    assert!(!replayed.segments[1].edit_protected);
    assert_eq!(replayed.doc_revision, 3);
}

#[test]
fn 離れた発話の置換をまとめて1操作で確定しundo1回で戻す() {
    // 本文内の「すべて置換」: 発話の中では後ろから、発話は文書順に並べる。
    let mut core = core();
    let before = core.view().clone();
    let (result, events) = core.execute(&Command::ReplaceInSegments {
        base_doc_revision: 1,
        ops: vec![
            TextOp::Replace {
                range: span((1, 2), (1, 3)),
                text: "N".into(),
            },
            TextOp::Replace {
                range: span((1, 0), (1, 1)),
                text: "K".into(),
            },
            TextOp::Delete {
                range: span((3, 0), (3, 1)),
            },
        ],
    });
    assert_eq!(result, CommandResult::Accepted);
    let replayed = replay(before, &events);
    assert_eq!(texts(&replayed), "KんNちは|今日は|れです");
    let (undo, events) = core.execute(&Command::Undo);
    assert_eq!(undo, CommandResult::Accepted);
    assert_eq!(
        texts(&replay(replayed, &events)),
        "こんにちは|今日は|晴れです"
    );

    // 発話をまたぐ範囲・挿入は拒否し、文書を変えない
    for ops in [
        vec![TextOp::Replace {
            range: span((1, 0), (2, 1)),
            text: "X".into(),
        }],
        vec![insert(1, 0, "A")],
    ] {
        let (result, events) = core.execute(&Command::ReplaceInSegments {
            base_doc_revision: core.revision(),
            ops,
        });
        assert!(
            matches!(result, CommandResult::Rejected { .. }),
            "{result:?}"
        );
        assert_eq!(events.len(), 0);
    }
    assert_eq!(texts(core.view()), "こんにちは|今日は|晴れです");
}

#[test]
fn segmentをまたぐ範囲の置換は1操作で確定し隣を結合しない() {
    let mut core = core();
    let before = core.view().clone();
    // 「こんにちは|今日は|晴れです」の「にちは|今日は|晴」を「X」に置き換える。
    let (result, events) = core.execute(&Command::CommitSegmentEdit {
        base_doc_revision: 1,
        ops: vec![TextOp::Replace {
            range: span((1, 2), (3, 1)),
            text: "X".into(),
        }],
    });
    assert_eq!(result, CommandResult::Accepted);
    let replayed = replay(before, &events);
    assert_eq!(&replayed, core.view());
    assert_eq!(texts(&replayed), "こんX|れです");
    // 先頭Segmentの話者は入力した文字にも引き継がれ、末尾Segmentは元の話者のまま。
    assert_eq!(
        replayed.segments[0].speaker_spans[0].speaker_id,
        Some(Id16(sp('a').to_string()))
    );

    let (undo, events) = core.execute(&Command::Undo);
    assert_eq!(undo, CommandResult::Accepted);
    let replayed = replay(replayed, &events);
    assert_eq!(texts(&replayed), "こんにちは|今日は|晴れです");
}

#[test]
fn 未確定の範囲の外へ広がる複数操作は拒否する() {
    let mut core = core();
    let (result, events) = core.execute(&Command::CommitSegmentEdit {
        base_doc_revision: 1,
        ops: vec![insert(1, 0, "A"), insert(3, 0, "B")],
    });
    assert_eq!(code(&result), Some(RejectCode::PendingEdit));
    assert_eq!(events.len(), 0);
    assert_eq!(texts(core.view()), "こんにちは|今日は|晴れです");
}

#[test]
fn 古い版を基準にした編集は対象が重ならなければ最新へ適用する() {
    let mut core = core();
    let first = core.execute(&Command::CommitSegmentEdit {
        base_doc_revision: 1,
        ops: vec![insert(1, 0, "A")],
    });
    assert_eq!(first.0, CommandResult::Accepted);
    // 同じ版1を基準にした別Segmentの編集（UIがまだ版2を受け取っていない）
    let second = core.execute(&Command::CommitSegmentEdit {
        base_doc_revision: 1,
        ops: vec![insert(3, 0, "B")],
    });
    assert_eq!(second.0, CommandResult::Accepted);
    assert_eq!(texts(core.view()), "Aこんにちは|今日は|B晴れです");
    // 同じSegmentを版1基準で編集すると、別の操作で変わっているため拒否
    let third = core.execute(&Command::CommitSegmentEdit {
        base_doc_revision: 1,
        ops: vec![insert(1, 0, "C")],
    });
    assert_eq!(code(&third.0), Some(RejectCode::StaleRevision));
    assert_eq!(third.1.len(), 0);
    // 存在しない版
    let unknown = core.execute(&Command::SplitSegment {
        base_doc_revision: 99,
        at: pos(1, 1),
    });
    assert_eq!(code(&unknown.0), Some(RejectCode::StaleRevision));
}

#[test]
fn ドメインの拒否理由を契約のコードで返す() {
    let mut core = core();
    let cases = [
        (
            Command::SplitSegment {
                base_doc_revision: 1,
                at: pos(1, 0),
            },
            RejectCode::SplitAtEdge,
        ),
        (
            Command::SplitSegment {
                base_doc_revision: 1,
                at: pos(1, 2),
            },
            RejectCode::SplitTimeUndetermined,
        ),
        (
            Command::MergeSegments {
                base_doc_revision: 1,
                segment_ids: vec![sid(1), sid(3)],
            },
            RejectCode::MergeNotAdjacent,
        ),
        (
            // 未確定編集の対象外Segmentへの編集（ADR-0002 I-8）
            Command::CommitSegmentEdit {
                base_doc_revision: 1,
                ops: vec![insert(1, 0, "X"), insert(3, 0, "Y")],
            },
            RejectCode::PendingEdit,
        ),
        (
            Command::CommitSegmentEdit {
                base_doc_revision: 1,
                ops: vec![insert(1, 1, "\u{0301}")],
            },
            RejectCode::GraphemeBoundary,
        ),
        (
            Command::SplitSegment {
                base_doc_revision: 1,
                at: TextPos {
                    segment_id: Id16("bad".into()),
                    offset: 0,
                },
            },
            RejectCode::InvariantViolation,
        ),
        (Command::Undo, RejectCode::InvariantViolation),
        (Command::StartRecording, RejectCode::NotImplemented),
    ];
    for (command, expected) in cases {
        let (result, events) = core.execute(&command);
        assert_eq!(code(&result), Some(expected), "{command:?}");
        assert_eq!(events.len(), 0);
    }
    assert_eq!(core.revision(), 1); // 拒否では状態を変えない
}

#[test]
fn 構造編集と話者変更の差分も往復できる() {
    let document = doc(
        vec![chunk(1, 0, 16_000), chunk(2, 16_000, 32_000)],
        vec![
            aligned(1, 0, 16_000, "abcd", Some(sp('a'))),
            aligned(2, 16_000, 32_000, "efgh", Some(sp('b'))),
        ],
    );
    let mut core = Core::new(
        document,
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let mut view = core.view().clone();
    let commands = [
        Command::SplitSegment {
            base_doc_revision: 1,
            at: pos(1, 2),
        },
        Command::MergeChunks {
            base_doc_revision: 2,
            chunk_ids: Vec::new(), // 発話と一緒に分かれるので、行う直前に入れる
        },
        Command::AssignSpeaker {
            base_doc_revision: 3,
            target: AssignSpeakerTarget::SpanAt { at: pos(2, 1) },
            speaker_id: None,
        },
        Command::Undo,
        Command::Undo,
        Command::Redo,
    ];
    for mut command in commands {
        if let Command::MergeChunks { chunk_ids, .. } = &mut command {
            *chunk_ids = view.chunks.iter().map(|c| c.id.clone()).collect();
        }
        let (result, events) = core.execute(&command);
        assert_eq!(result, CommandResult::Accepted, "{command:?}");
        view = replay(view, &events);
        assert_eq!(&view, core.view(), "{command:?}");
    }
    assert_eq!(view.chunks.len(), 1);
    assert_eq!(texts(&view), "ab|cd|efgh");
}

#[test]
fn コアアクターは購読時に全体を送りコマンドのイベントを順に配る() {
    let handle = CoreHandle::spawn(core());
    let received = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&received);
    handle.subscribe(Box::new(move |e| {
        sink.lock().unwrap().push(e.clone());
        true
    }));
    // 一度だけ受け取って購読をやめる受け取り口
    let once = Arc::new(Mutex::new(0));
    let counter = Arc::clone(&once);
    handle.subscribe(Box::new(move |_| {
        *counter.lock().unwrap() += 1;
        false
    }));

    let result = handle.execute(Command::CommitSegmentEdit {
        base_doc_revision: 1,
        ops: vec![insert(1, 5, "。")],
    });
    assert_eq!(result, CommandResult::Accepted);
    drop(handle); // 受け付け済みの処理を終えてから止まる

    let received = received.lock().unwrap();
    assert!(matches!(received[0], CoreEvent::DocumentSnapshot { .. }));
    assert!(
        received
            .iter()
            .any(|e| matches!(e, CoreEvent::DocumentPatch { patch } if patch.doc_revision == 2))
    );
    assert_eq!(*once.lock().unwrap(), 1);
}

#[test]
fn actor_subscription_is_removed_explicitly() {
    let handle = CoreHandle::spawn(core());
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&calls);
    let id = handle
        .subscribe_tracked(Box::new(move |_| {
            observed.fetch_add(1, Ordering::SeqCst);
            true
        }))
        .expect("subscription should be installed");
    assert!(
        calls.load(Ordering::SeqCst) > 0,
        "initial snapshot is delivered"
    );

    handle.unsubscribe(id);
    let before = calls.load(Ordering::SeqCst);
    assert_eq!(
        handle.execute(Command::SetVolume { volume: 0.5 }),
        CommandResult::Accepted
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        before,
        "events after unsubscribe must not reach the removed sink"
    );
}

/// W1-3: 発話境界の移動は 1 つの Undo 単位で、拒否は契約のコードで返す。
#[test]
fn w1_3_発話境界の移動はundoでき拒否理由を契約のコードで返す() {
    use contract::SamplePos;
    let mut core = core();
    let ranges = |core: &Core| -> Vec<(u64, u64)> {
        core.view()
            .segments
            .iter()
            .map(|s| (s.start.0, s.end.0))
            .collect()
    };
    let before = ranges(&core);
    let (result, events) = core.execute(&Command::MoveSegmentBoundary {
        base_doc_revision: 1,
        segment_id: sid(1),
        to: SamplePos(4_000),
    });
    assert_eq!(result, CommandResult::Accepted);
    assert_ne!(events.len(), 0);
    assert_eq!(
        ranges(&core),
        vec![(0, 4_000), (4_000, 20_000), (20_000, 32_000)]
    );
    let ids: Vec<_> = core.view().segments.iter().map(|s| s.id.clone()).collect();
    assert_eq!(ids, vec![sid(1), sid(2), sid(3)], "IDは変えない");
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(ranges(&core), before);
    assert_eq!(core.execute(&Command::Redo).0, CommandResult::Accepted);
    assert_eq!(ranges(&core)[0], (0, 4_000));

    let revision = core.revision();
    for (segment, to, expected) in [
        (2, 21_000, RejectCode::SegmentsNotAdjacent),
        (3, 31_000, RejectCode::SegmentsNotAdjacent),
        (1, 25_000, RejectCode::NoValidTime),
        (1, 0, RejectCode::NoValidTime),
    ] {
        let (result, events) = core.execute(&Command::MoveSegmentBoundary {
            base_doc_revision: revision,
            segment_id: sid(segment),
            to: SamplePos(to),
        });
        assert_eq!(code(&result), Some(expected), "segment {segment} to {to}");
        assert_eq!(events.len(), 0);
    }
}

/// 校正の印: 確認済み・見出し・メモは 1 操作ずつ Undo でき、分割・結合で引き継ぐ。
#[test]
fn 確認済みと見出しメモはundoでき分割と結合で引き継ぐ() {
    let mut core = core();
    let (result, _) = core.execute(&Command::SetSegmentsReviewed {
        base_doc_revision: core.revision(),
        segment_ids: vec![sid(1), sid(2)],
        reviewed: true,
    });
    assert_eq!(result, CommandResult::Accepted);
    let reviewed: Vec<bool> = core.view().segments.iter().map(|s| s.reviewed).collect();
    assert_eq!(reviewed, vec![true, true, false]);

    let (result, _) = core.execute(&Command::SetSegmentNote {
        base_doc_revision: core.revision(),
        segment_id: sid(1),
        heading: Some("  議題1  ".into()),
        note: Some("要確認".into()),
    });
    assert_eq!(result, CommandResult::Accepted);
    let first = core.view().segments[0].clone();
    assert_eq!(first.heading.as_deref(), Some("議題1"), "前後の空白は除く");
    assert_eq!(first.note.as_deref(), Some("要確認"));

    // 見出しに改行は入れられない
    let (result, events) = core.execute(&Command::SetSegmentNote {
        base_doc_revision: core.revision(),
        segment_id: sid(1),
        heading: Some("a\nb".into()),
        note: None,
    });
    assert_eq!(code(&result), Some(RejectCode::InvalidSetting));
    assert_eq!(events.len(), 0);

    // 1 と 2 を結合: 見出しは 1 のもの、確認済みは両方確認済みなので残る
    let (result, _) = core.execute(&Command::MergeSegments {
        base_doc_revision: core.revision(),
        segment_ids: vec![sid(1), sid(2)],
    });
    assert_eq!(result, CommandResult::Accepted);
    let merged = core.view().segments[0].clone();
    assert!(merged.reviewed);
    assert_eq!(merged.heading.as_deref(), Some("議題1"));

    // 結合・見出し・確認済みを順に戻す
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(core.view().segments[0].heading, None);
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert!(core.view().segments.iter().all(|s| !s.reviewed));
}

fn history(core: &mut Core, segment: Option<Id16>) -> (Vec<contract::ChangeRecordView>, u32, bool) {
    let (result, events) = core.execute(&Command::GetChangeHistory {
        segment_id: segment,
    });
    assert_eq!(result, CommandResult::Accepted);
    match events.into_iter().next() {
        Some(CoreEvent::ChangeHistory {
            records,
            total,
            verified,
            ..
        }) => (records, total, verified),
        other => panic!("ChangeHistory が届く: {other:?}"),
    }
}

#[test]
fn 発話単位の変更履歴を編集者名つきで残し_元に戻すも1件として足す() {
    let mut core = core();
    let (result, _) = core.execute(&Command::SetChangeHistorySettings {
        editor_name: Some("  佐藤  ".into()),
        record_changes: None,
    });
    assert_eq!(result, CommandResult::Accepted);
    let (result, _) = core.execute(&Command::CommitSegmentEdit {
        base_doc_revision: core.revision(),
        ops: vec![TextOp::Replace {
            range: span((1, 0), (1, 2)),
            text: "コン".into(),
        }],
    });
    assert_eq!(result, CommandResult::Accepted);
    let (result, _) = core.execute(&Command::Undo);
    assert_eq!(result, CommandResult::Accepted);
    let (result, _) = core.execute(&Command::Redo);
    assert_eq!(result, CommandResult::Accepted);

    let (records, total, verified) = history(&mut core, None);
    assert_eq!(total, 3);
    assert!(verified);
    // 新しい順
    let labels: Vec<&str> = records.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(
        labels,
        ["やり直し: 本文編集", "元に戻す: 本文編集", "本文編集"]
    );
    assert!(
        records.iter().all(|r| r.author == "佐藤"),
        "前後の空白は除く"
    );
    let edit = &records[2].segments[0];
    assert_eq!(edit.segment_id, sid(1));
    assert_eq!(edit.before.as_deref(), Some("こんにちは"));
    assert_eq!(edit.after.as_deref(), Some("コンにちは"));
    let undo = &records[1].segments[0];
    assert_eq!(undo.before.as_deref(), Some("コンにちは"));
    assert_eq!(undo.after.as_deref(), Some("こんにちは"));

    // 発話で絞る: 2 番目の発話には記録が無い
    assert_eq!(history(&mut core, Some(sid(2))).1, 0);
    assert_eq!(history(&mut core, Some(sid(1))).1, 3);

    // 結合は消えた発話を after 無しで残す
    let (result, _) = core.execute(&Command::MergeSegments {
        base_doc_revision: core.revision(),
        segment_ids: vec![sid(1), sid(2)],
    });
    assert_eq!(result, CommandResult::Accepted);
    let (records, ..) = history(&mut core, Some(sid(2)));
    assert_eq!(records[0].label, "発話結合");
    let gone = records[0]
        .segments
        .iter()
        .find(|s| s.segment_id == sid(2))
        .unwrap();
    assert_eq!(gone.after, None);

    // 記録しない設定にすると足さない
    let (result, _) = core.execute(&Command::SetChangeHistorySettings {
        editor_name: None,
        record_changes: Some(false),
    });
    assert_eq!(result, CommandResult::Accepted);
    core.execute(&Command::Undo);
    assert_eq!(history(&mut core, None).1, 4);

    // 改行を含む名前は断る
    let (result, _) = core.execute(&Command::SetChangeHistorySettings {
        editor_name: Some("a\nb".into()),
        record_changes: None,
    });
    assert_eq!(code(&result), Some(RejectCode::InvalidSetting));
}

#[test]
fn 改段落と段落の結合は1回の元に戻すで戻る() {
    let document = doc(
        vec![chunk(1, 0, 48_000)],
        vec![
            aligned(1, 0, 16_000, "abcd", Some(sp('a'))),
            aligned(2, 16_000, 32_000, "efgh", Some(sp('a'))),
            aligned(3, 32_000, 48_000, "ijkl", Some(sp('b'))),
        ],
    );
    let mut core = Core::new(
        document,
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let id = |c: char| Some(Id16(c.to_string().repeat(16)));
    let speaker_of =
        |core: &Core, i: usize| core.view().segments[i].speaker_spans[0].speaker_id.clone();
    // Enter: 話者はそのまま、後ろの発話に段落の印。
    let command = Command::BreakParagraph {
        base_doc_revision: 1,
        at: pos(1, 2),
        speakers: None,
    };
    assert_eq!(core.execute(&command).0, CommandResult::Accepted);
    assert_eq!(texts(core.view()), "ab|cd|efgh|ijkl");
    assert!(core.view().segments[1].paragraph);
    assert_eq!(speaker_of(&core, 1), id('a'));
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(texts(core.view()), "abcd|efgh|ijkl");
    // Shift+Enter: 分割と、後ろの発話・段落の残りの話者を 1 回で変える。
    let command = Command::BreakParagraph {
        base_doc_revision: core.revision(),
        at: pos(1, 2),
        speakers: Some(contract::BreakSpeakers {
            before: id('a'),
            after: id('b'),
            following: vec![sid(2)],
        }),
    };
    assert_eq!(core.execute(&command).0, CommandResult::Accepted);
    assert_eq!(speaker_of(&core, 0), id('a'));
    assert_eq!(speaker_of(&core, 1), id('b'));
    assert_eq!(speaker_of(&core, 2), id('b'));
    assert!(!core.view().segments[1].paragraph);
    core.execute(&Command::Undo);
    assert_eq!(texts(core.view()), "abcd|efgh|ijkl");
    assert_eq!(speaker_of(&core, 1), id('a'));
    // Backspace: 段落の話者をそろえる。
    let command = Command::JoinParagraph {
        base_doc_revision: core.revision(),
        segment_ids: vec![sid(3)],
        speaker_id: id('a'),
    };
    assert_eq!(core.execute(&command).0, CommandResult::Accepted);
    assert_eq!(speaker_of(&core, 2), id('a'));
    core.execute(&Command::Undo);
    assert_eq!(speaker_of(&core, 2), id('b'));
}

#[test]
fn 時刻の無い位置でも改段落でき段落の始まりだけを差し替えられる() {
    let starts = |core: &Core| core.view().segments[0].paragraph_starts.clone();
    let mut core = core();
    let original = texts(core.view());
    let command = Command::BreakParagraph {
        base_doc_revision: 1,
        at: pos(1, 2),
        speakers: None,
    };
    assert_eq!(core.execute(&command).0, CommandResult::Accepted);
    assert_eq!(
        (texts(core.view()), starts(&core)),
        (original.clone(), vec![2])
    );
    // 本文の操作の後に、どちら側へ打ったかを伝える（前の段落の終わりに X）。
    let paragraphs = |starts: &[u32]| TextOp::Paragraphs {
        segment_id: sid(1),
        starts: starts.to_vec(),
    };
    let command = Command::CommitSegmentEdit {
        base_doc_revision: core.revision(),
        ops: vec![insert(1, 2, "X"), paragraphs(&[3])],
    };
    assert_eq!(core.execute(&command).0, CommandResult::Accepted);
    assert_eq!(starts(&core), [3]);
    // 印だけを外す（段落をつなげる）。1 回ずつ元に戻る。
    let command = Command::CommitSegmentEdit {
        base_doc_revision: core.revision(),
        ops: vec![paragraphs(&[])],
    };
    assert_eq!(core.execute(&command).0, CommandResult::Accepted);
    assert_eq!(starts(&core), [] as [u32; 0]);
    core.execute(&Command::Undo);
    assert_eq!(starts(&core), [3]);
    core.execute(&Command::Undo);
    assert_eq!(
        (texts(core.view()), starts(&core)),
        (original.clone(), vec![2])
    );
    core.execute(&Command::Undo);
    assert_eq!(starts(&core), [] as [u32; 0]);
    core.execute(&Command::Redo);
    assert_eq!(starts(&core), [2]);
    // 複数行の貼り付けは 1 回で元に戻る。
    let command = Command::CommitSegmentEdit {
        base_doc_revision: core.revision(),
        ops: vec![insert(1, 1, "A\r\n\r\nB")],
    };
    assert_eq!(core.execute(&command).0, CommandResult::Accepted);
    assert_eq!(starts(&core), [2, 4]);
    core.execute(&Command::Undo);
    assert_eq!((texts(core.view()), starts(&core)), (original, vec![2]));
    // 話者を変える改段落は、今までどおり時刻の無い位置では断る。
    let command = Command::BreakParagraph {
        base_doc_revision: core.revision(),
        at: pos(1, 1),
        speakers: Some(contract::BreakSpeakers {
            before: None,
            after: None,
            following: Vec::new(),
        }),
    };
    assert!(matches!(
        core.execute(&command).0,
        CommandResult::Rejected {
            code: RejectCode::SplitTimeUndetermined,
            ..
        }
    ));
}
