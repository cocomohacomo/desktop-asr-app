//! UX-05: 話者の作成・改名・統合と Undo/Redo。

use app_core::projection::apply_patch;
use app_core::{Core, SpeakerEntry};
use contract::{Command, CommandResult, CoreEvent, DocumentView, Id16, RejectCode};
use domain::testing::{SequentialIdSource, sp, standard};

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

fn id(c: char) -> Id16 {
    Id16(sp(c).to_string())
}

fn code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Rejected { code, .. } => Some(*code),
        CommandResult::Accepted => None,
    }
}

fn replay(mut view: DocumentView, events: &[CoreEvent]) -> DocumentView {
    for event in events {
        match event {
            CoreEvent::DocumentPatch { patch } => view = apply_patch(&view, patch).expect("適用"),
            CoreEvent::DocumentSnapshot { document } => view = document.clone(),
            _ => {}
        }
    }
    view
}

fn names(view: &DocumentView) -> Vec<String> {
    view.speakers.iter().map(|s| s.name.clone()).collect()
}

fn span_count(view: &DocumentView, speaker: &Id16) -> usize {
    view.segments
        .iter()
        .flat_map(|s| &s.speaker_spans)
        .filter(|s| s.speaker_id.as_ref() == Some(speaker))
        .count()
}

fn run(core: &mut Core, view: DocumentView, command: &Command) -> DocumentView {
    let (result, events) = core.execute(command);
    assert_eq!(result, CommandResult::Accepted, "{command:?}");
    let replayed = replay(view, &events);
    assert_eq!(&replayed, core.view());
    replayed
}

#[test]
fn 作成と改名はundoとredoで戻り進む() {
    let mut core = core();
    let view = core.view().clone();
    let view = run(
        &mut core,
        view,
        &Command::CreateSpeaker {
            name: "  佐藤 蓮 ".into(),
        },
    );
    assert_eq!(names(&view), ["A", "B", "佐藤 蓮"]);
    let created = view.speakers[2].id.clone();
    let view = run(
        &mut core,
        view,
        &Command::RenameSpeaker {
            speaker_id: created.clone(),
            name: "佐藤".into(),
        },
    );
    assert_eq!(names(&view), ["A", "B", "佐藤"]);

    let view = run(&mut core, view, &Command::Undo);
    assert_eq!(names(&view), ["A", "B", "佐藤 蓮"]);
    let view = run(&mut core, view, &Command::Undo);
    assert_eq!(names(&view), ["A", "B"]);
    let view = run(&mut core, view, &Command::Redo);
    assert_eq!(names(&view), ["A", "B", "佐藤 蓮"]);
    assert_eq!(view.speakers[2].id, created);
    let view = run(&mut core, view, &Command::Redo);
    assert_eq!(names(&view), ["A", "B", "佐藤"]);
}

#[test]
fn 統合は参照の付け替えと一覧の削除を1操作で行う() {
    let mut core = core();
    let before = core.view().clone();
    assert!(span_count(&before, &id('a')) > 0);
    let texts: Vec<String> = before.segments.iter().map(|s| s.text.clone()).collect();

    let view = run(
        &mut core,
        before.clone(),
        &Command::MergeSpeakers {
            base_doc_revision: before.doc_revision,
            source_id: id('a'),
            target_id: id('b'),
        },
    );
    assert_eq!(names(&view), ["B"]);
    assert_eq!(span_count(&view, &id('a')), 0);
    // 本文・Segment 構成は変わらない。
    let after: Vec<String> = view.segments.iter().map(|s| s.text.clone()).collect();
    assert_eq!(after, texts);

    let view = run(&mut core, view, &Command::Undo);
    assert_eq!(names(&view), ["A", "B"]);
    assert_eq!(view.segments, before.segments);
    let view = run(&mut core, view, &Command::Redo);
    assert_eq!(names(&view), ["B"]);
    assert_eq!(span_count(&view, &id('a')), 0);
}

#[test]
fn 不正な名前と不明な話者は拒否し状態を変えない() {
    let mut core = core();
    let before = core.view().clone();
    let cases = [
        (
            Command::CreateSpeaker { name: " ".into() },
            RejectCode::InvalidSetting,
        ),
        (
            Command::CreateSpeaker { name: "A".into() },
            RejectCode::InvalidSetting,
        ),
        (
            Command::CreateSpeaker {
                name: "あ".repeat(65),
            },
            RejectCode::InvalidSetting,
        ),
        (
            Command::RenameSpeaker {
                speaker_id: id('a'),
                name: "B".into(),
            },
            RejectCode::InvalidSetting,
        ),
        (
            Command::RenameSpeaker {
                speaker_id: id('z'),
                name: "Z".into(),
            },
            RejectCode::UnknownItem,
        ),
        (
            Command::MergeSpeakers {
                base_doc_revision: 1,
                source_id: id('a'),
                target_id: id('a'),
            },
            RejectCode::InvalidSetting,
        ),
        (
            Command::MergeSpeakers {
                base_doc_revision: 1,
                source_id: id('a'),
                target_id: id('z'),
            },
            RejectCode::UnknownItem,
        ),
        (
            Command::MergeSpeakers {
                base_doc_revision: 99,
                source_id: id('a'),
                target_id: id('b'),
            },
            RejectCode::StaleRevision,
        ),
    ];
    for (command, expected) in cases {
        let (result, events) = core.execute(&command);
        assert_eq!(code(&result), Some(expected), "{command:?}");
        assert_eq!(events.len(), 0);
    }
    assert_eq!(core.view(), &before);
    // 名前を変えない改名は何もしない。
    let (result, events) = core.execute(&Command::RenameSpeaker {
        speaker_id: id('a'),
        name: " A ".into(),
    });
    assert_eq!(result, CommandResult::Accepted);
    assert_eq!(events.len(), 0);
}

#[test]
fn 削除は参照を未割り当てに戻し_undo_で戻る() {
    let mut core = core();
    let before = core.view().clone();
    assert!(span_count(&before, &id('a')) > 0);
    let view = run(
        &mut core,
        before.clone(),
        &Command::DeleteSpeaker {
            base_doc_revision: before.doc_revision,
            speaker_id: id('a'),
        },
    );
    assert_eq!(names(&view), ["B"]);
    assert_eq!(span_count(&view, &id('a')), 0);
    let view = run(&mut core, view, &Command::Undo);
    assert_eq!(names(&view), ["A", "B"]);
    assert_eq!(view.segments, before.segments);
}

#[test]
fn 役割を付け外しでき_undo_の対象になる() {
    let mut core = core();
    let view = core.view().clone();
    let view = run(
        &mut core,
        view,
        &Command::SetSpeakerRole {
            speaker_id: id('a'),
            role: Some("  司会 ".into()),
        },
    );
    assert_eq!(view.speakers[0].role.as_deref(), Some("司会"));
    let view = run(
        &mut core,
        view,
        &Command::SetSpeakerRole {
            speaker_id: id('a'),
            role: Some(String::new()),
        },
    );
    assert_eq!(view.speakers[0].role, None);
    let view = run(&mut core, view, &Command::Undo);
    assert_eq!(view.speakers[0].role.as_deref(), Some("司会"));
}

#[test]
fn 話者名の全角の数字は半角にし_同じ番号の話者を重ねない() {
    let mut core = core();
    let create = |core: &mut Core, name: &str| {
        core.execute(&Command::CreateSpeaker { name: name.into() })
            .0
    };
    assert_eq!(create(&mut core, "話者１２"), CommandResult::Accepted);
    assert_eq!(names(core.view()), ["A", "B", "話者12"]);
    for name in ["話者１２", "話者12"] {
        assert!(matches!(
            create(&mut core, name),
            CommandResult::Rejected {
                code: RejectCode::InvalidSetting,
                ..
            }
        ));
    }
    let rename = Command::RenameSpeaker {
        speaker_id: id('a'),
        name: "話者３".into(),
    };
    assert_eq!(core.execute(&rename).0, CommandResult::Accepted);
    assert_eq!(names(core.view()), ["話者3", "B", "話者12"]);
}
