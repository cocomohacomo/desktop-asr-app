//! 確定後の自動置き換えと提案（16.37.2, ADR-0007）。

use app_core::{AudioTrack, Core, EngineAvailability};
use asr_adapter::{AsrEvent, Delivery, EventKind};
use contract::{
    AutoReplacedKind, Command, CommandResult, RejectCode, SegmentView, SuggestionKind, TextOp,
    TextPos, TextSpan,
};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

const RATE: u32 = 16_000;

fn core() -> Core {
    let mut core = Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    core.set_engine(EngineAvailability::Ready);
    let track = AudioTrack::from_16k_mono("/tmp/a.wav", vec![0.0_f32; RATE as usize * 10].into());
    assert_eq!(core.import_audio(track).0, CommandResult::Accepted);
    core.start_recognition().unwrap();
    core
}

/// 確定（`t0_unix` で後のイベントと結びつく）。
fn final_at(core: &mut Core, text: &str, at: f64) {
    let event = AsrEvent {
        t0: at,
        t1: at + 1.0,
        speech_t0: at,
        speech_t1: at + 1.0,
        t0_unix: 1000.0 + at,
        t1_unix: 1001.0 + at,
        ..AsrEvent::new(EventKind::Final, text)
    };
    core.apply_delivery(Delivery::Event(event));
}

fn text_event(kind: EventKind, text: &str, at: f64) -> AsrEvent {
    AsrEvent {
        t0_unix: 1000.0 + at,
        t1_unix: 1001.0 + at,
        ..AsrEvent::new(kind, text)
    }
}

fn segment(core: &Core, index: usize) -> SegmentView {
    SegmentView::clone(&core.view().segments[index])
}

fn edit(core: &mut Core, index: usize, from: u32, to: u32, text: &str) {
    let id = segment(core, index).id;
    let pos = |offset| TextPos {
        segment_id: id.clone(),
        offset,
    };
    let result = core.execute(&Command::CommitSegmentEdit {
        base_doc_revision: core.revision(),
        ops: vec![TextOp::Replace {
            range: TextSpan {
                start: pos(from),
                end: pos(to),
            },
            text: text.into(),
        }],
    });
    assert_eq!(result.0, CommandResult::Accepted);
}

#[test]
fn 未編集の確定は正文で置き換わり_undo_で戻る() {
    let mut core = core();
    final_at(&mut core, "えーと、きょうは晴れ。", 0.0);
    core.apply_delivery(Delivery::Event(text_event(
        EventKind::Normalized,
        "今日は晴れ。",
        0.0,
    )));
    let s = segment(&core, 0);
    assert_eq!(s.text, "今日は晴れ。");
    assert!(!s.edit_protected, "機械の置き換えは編集済みにしない");
    assert_eq!(
        s.auto_replaced.map(|a| a.kind),
        Some(AutoReplacedKind::Normalized)
    );
    assert_eq!(s.suggestions, Vec::new());

    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    let s = segment(&core, 0);
    assert_eq!(s.text, "えーと、きょうは晴れ。");
    assert!(s.auto_replaced.is_none());
}

#[test]
fn 編集済みの確定には提案を出し_適用は利用者の編集になる() {
    let mut core = core();
    final_at(&mut core, "きょうは晴れ。", 0.0);
    // 利用者が末尾を直す（「晴れ」→「雨」）。
    edit(&mut core, 0, 4, 6, "雨");
    core.apply_delivery(Delivery::Event(text_event(
        EventKind::Normalized,
        "今日は晴れ。",
        0.0,
    )));
    let s = segment(&core, 0);
    assert_eq!(s.text, "きょうは雨。", "編集済みは置き換えない");
    assert_eq!(s.suggestions.len(), 1);
    let suggestion = s.suggestions[0].clone();
    assert_eq!(suggestion.kind, SuggestionKind::Normalized);
    assert_eq!((suggestion.from, suggestion.to), (0, 3));
    assert_eq!(suggestion.replacement, "今日");

    let result = core.execute(&Command::ApplySuggestion {
        base_doc_revision: core.revision(),
        segment_id: s.id.clone(),
        suggestion_id: suggestion.id.clone(),
    });
    assert_eq!(result.0, CommandResult::Accepted);
    let s = segment(&core, 0);
    assert_eq!(s.text, "今日は雨。");
    assert_eq!(s.suggestions, Vec::new());
    assert!(s.edit_protected);
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(segment(&core, 0).text, "きょうは雨。");

    // 使えなくなった提案。
    let result = core.execute(&Command::ApplySuggestion {
        base_doc_revision: core.revision(),
        segment_id: s.id,
        suggestion_id: "sg-999".into(),
    });
    assert!(matches!(
        result.0,
        CommandResult::Rejected {
            code: RejectCode::UnknownItem,
            ..
        }
    ));
}

#[test]
fn 採用されていない補正と同音語は提案_取り下げられる() {
    let mut core = core();
    final_at(&mut core, "きしゃが来た。", 0.0);
    // 補正の提案（選択肢あり）。
    let correction = AsrEvent {
        correction_applied: false,
        correction_options: Some(r#"[{"text":"記者が来た。","prob":0.4}]"#.into()),
        raw_text: Some("きしゃが来た。".into()),
        ..text_event(EventKind::Correction, "記者が来た。", 0.0)
    };
    core.apply_delivery(Delivery::Event(correction));
    // 選択肢の無い結果は提案にしない。
    core.apply_delivery(Delivery::Event(text_event(
        EventKind::Correction,
        "【きしゃ】が来た。",
        0.0,
    )));
    let s = segment(&core, 0);
    assert_eq!(s.text, "きしゃが来た。");
    assert_eq!(s.suggestions.len(), 1);
    assert_eq!(s.suggestions[0].kind, SuggestionKind::Correction);
    assert_eq!(s.suggestions[0].replacement, "記者");

    // 同音語（正文は同じ、選択肢 2 つ = 同じ箇所の候補）。
    let normalized = AsrEvent {
        correction_options: Some(
            r#"{"choices":[{"id":1,"final":0,"at":0,"len":3,"reading":"きしゃ","current":"きしゃ","options":[{"text":"汽車","p":0.5},{"text":"記者","p":0.3}]}]}"#
                .into(),
        ),
        ..text_event(EventKind::Normalized, "きしゃが来た。", 0.0)
    };
    core.apply_delivery(Delivery::Event(normalized));
    let s = segment(&core, 0);
    let homophones: Vec<_> = s
        .suggestions
        .iter()
        .filter(|x| x.kind == SuggestionKind::Homophone)
        .collect();
    assert_eq!(homophones.len(), 2);
    assert!(homophones.iter().all(|h| (h.from, h.to) == (0, 3)));

    let undo_before = core.execute(&Command::DismissSuggestion {
        segment_id: s.id.clone(),
        suggestion_id: homophones[0].id.clone(),
    });
    assert_eq!(undo_before.0, CommandResult::Accepted);
    let s = segment(&core, 0);
    assert_eq!(s.text, "きしゃが来た。", "取り下げは本文を変えない");
    assert!(
        s.suggestions
            .iter()
            .all(|x| x.kind != SuggestionKind::Homophone),
        "同じ箇所の候補はまとめて消える"
    );
    assert_eq!(s.suggestions.len(), 1);
}

#[test]
fn 採用された補正は置き換え_続く正文も反映する() {
    let mut core = core();
    final_at(&mut core, "きしゃが来た。", 0.0);
    final_at(&mut core, "次の文。", 2.0);
    let applied = AsrEvent {
        correction_applied: true,
        raw_text: Some("きしゃが来た。".into()),
        ..text_event(EventKind::Correction, "記者が来た。", 0.0)
    };
    core.apply_delivery(Delivery::Event(applied));
    let s = segment(&core, 0);
    assert_eq!(s.text, "記者が来た。");
    assert_eq!(
        s.auto_replaced.map(|a| a.kind),
        Some(AutoReplacedKind::Corrected)
    );
    core.apply_delivery(Delivery::Event(text_event(
        EventKind::Normalized,
        "記者が来ました。",
        0.0,
    )));
    assert_eq!(segment(&core, 0).text, "記者が来ました。");
    assert_eq!(segment(&core, 1).text, "次の文。", "ほかの確定は変えない");
    // 知らない確定のイベントは無視する。
    core.apply_delivery(Delivery::Event(text_event(
        EventKind::Normalized,
        "無関係",
        9.0,
    )));
    assert_eq!(segment(&core, 1).text, "次の文。");
}
