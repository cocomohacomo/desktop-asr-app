//! 改段落で分かれた発話の話者を、声から判定する（ADR-0002 I-25）。

use app_core::{AudioTrack, Core, EngineAvailability, RecognitionInput};
use asr_adapter::{AsrEvent, Delivery, EventKind};
use contract::{
    AssignSpeakerTarget, BreakSpeakers, Command, CommandResult, Id16, ProjectAsrSetting, TextPos,
};
use domain::testing::SequentialIdSource;
use domain::{JobId, SampleRate, TranscriptDocument};

const RATE: u32 = 16_000;

/// 1 文字 0.2 秒の Final。
fn spoken(chars: u32, start: f64, speaker: &str) -> AsrEvent {
    let text: String = (0..chars)
        .map(|i| char::from_u32(0x3042 + i).unwrap())
        .collect();
    let at = |i: u32| start + 0.2 * f64::from(i);
    AsrEvent {
        t0: start,
        t1: at(chars),
        speech_t0: start,
        speech_t1: at(chars),
        raw_text: Some(text.clone()),
        char_times: (0..chars).map(at).collect(),
        speaker: Some(speaker.into()),
        ..AsrEvent::new(EventKind::Final, text)
    }
}

fn hear(core: &mut Core, event: AsrEvent) {
    core.apply_delivery(Delivery::Event(event));
}

/// 0〜3 秒が spk_0、3〜6 秒が `second`、6〜10 秒が spk_0（途中で人が替わる発話のつもり）。
fn core(second: &str) -> Core {
    let mut core = Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    core.set_engine(EngineAvailability::Ready);
    let samples = vec![0.0_f32; RATE as usize * 10];
    core.import_audio(AudioTrack::from_16k_mono("/tmp/a.wav", samples.into()));
    let (job, _, _) = core.start_recognition().unwrap();
    hear(&mut core, spoken(15, 0.0, "spk_0"));
    hear(&mut core, spoken(15, 3.0, second));
    hear(&mut core, spoken(20, 6.0, "spk_0"));
    core.finish_job(job.id, None);
    core
}

fn segment(core: &Core, index: usize) -> Id16 {
    Id16(core.document().segments()[index].id().to_string())
}

fn split(core: &mut Core, offset: u32, speakers: Option<BreakSpeakers>) {
    let command = Command::BreakParagraph {
        base_doc_revision: core.revision(),
        at: TextPos {
            segment_id: segment(core, 2),
            offset,
        },
        speakers,
    };
    assert_eq!(core.execute(&command).0, CommandResult::Accepted);
}

/// 各発話の話者の名前。
fn speakers(core: &Core) -> Vec<String> {
    let segments = core.document().segments().iter();
    segments
        .map(|s| {
            let speaker = s.chars()[0].speaker;
            assert!(s.chars().iter().all(|c| c.speaker == speaker));
            let entry = core.speakers().iter().find(|e| Some(e.id) == speaker);
            entry.map_or("-".into(), |e| e.name.clone())
        })
        .collect()
}

/// 文字の再認識を（文字を変えずに）終え、次に始まる判定の、つないだ音の長さ（秒）を返す。
fn check(core: &mut Core) -> Option<(JobId, Vec<usize>)> {
    while let Some((job, input, _)) = core.start_text_recognition() {
        if let RecognitionInput::Joined(parts) = input {
            let seconds = |part: &RecognitionInput| match part {
                RecognitionInput::Samples(samples) => samples.len() / RATE as usize,
                other => panic!("{other:?}"),
            };
            return Some((job.id, parts.iter().map(seconds).collect()));
        }
        core.finish_job(job.id, None);
    }
    None
}

#[test]
fn 分かれた発話を見本の声と比べて話者を付け_1回で元に戻せる() {
    let mut core = core("spk_1");
    assert_eq!(speakers(&core), ["話者1", "話者2", "話者1"]);
    split(&mut core, 10, None);
    assert_eq!(speakers(&core)[2..], ["話者1", "話者1"]);
    let (job, parts) = check(&mut core).unwrap();
    // 話者 1・話者 2 の見本と、両側。間に 1 秒の無音が入る。
    assert_eq!(parts, [3, 3, 2, 2]);
    // このセッションの話者 ID は、前のセッションとは別のもの。
    hear(&mut core, spoken(15, 0.0, "spk_0"));
    hear(&mut core, spoken(15, 4.0, "spk_9"));
    hear(&mut core, spoken(10, 8.0, "spk_0"));
    hear(&mut core, spoken(10, 11.0, "spk_0"));
    // 最後の付け直しを使う。
    hear(
        &mut core,
        AsrEvent {
            kind: EventKind::Relabel,
            turn_index: 0,
            speaker_count: 1,
            ..spoken(10, 11.0, "spk_9")
        },
    );
    let text: Vec<_> = core
        .document()
        .segments()
        .iter()
        .map(|s| s.text().to_owned())
        .collect();
    core.finish_job(job, None);
    assert_eq!(speakers(&core)[2..], ["話者1", "話者2"]);
    let after: Vec<_> = core
        .document()
        .segments()
        .iter()
        .map(|s| s.text().to_owned())
        .collect();
    assert_eq!(text, after);
    assert_eq!(check(&mut core), None);

    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(speakers(&core), ["話者1", "話者2", "話者1"]);
    assert_eq!(core.execute(&Command::Redo).0, CommandResult::Accepted);
    assert_eq!(speakers(&core)[2..], ["話者1", "話者2"]);
}

#[test]
fn 文書にいない声は新しい話者にし_元に戻すと一覧からも消える() {
    let mut core = core("spk_0");
    split(&mut core, 10, None);
    let (job, parts) = check(&mut core).unwrap();
    assert_eq!(parts, [3, 3, 2, 2]);
    hear(&mut core, spoken(15, 0.0, "spk_0"));
    hear(&mut core, spoken(15, 4.0, "spk_0"));
    hear(&mut core, spoken(10, 8.0, "spk_0"));
    hear(&mut core, spoken(10, 11.0, "spk_1"));
    core.finish_job(job, None);
    assert_eq!(speakers(&core), ["話者1", "話者1", "話者1", "話者2"]);
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(core.speakers().len(), 1);
    assert_eq!(core.execute(&Command::Redo).0, CommandResult::Accepted);
    assert_eq!(speakers(&core), ["話者1", "話者1", "話者1", "話者2"]);
}

#[test]
fn 利用者が決めた話者は変えず_譲った判定はやり直す() {
    let mut core = core("spk_1");
    // 決めてから分けた発話は、判定しない。
    let assign = |core: &mut Core, index: usize, speaker: usize| {
        let command = Command::AssignSpeaker {
            base_doc_revision: core.revision(),
            target: AssignSpeakerTarget::Segments {
                segment_ids: vec![segment(core, index)],
            },
            speaker_id: Some(Id16(core.speakers()[speaker].id.to_string())),
        };
        assert_eq!(core.execute(&command).0, CommandResult::Accepted);
    };
    assign(&mut core, 2, 1);
    split(&mut core, 10, None);
    assert_eq!(check(&mut core), None);
    for _ in 0..2 {
        core.execute(&Command::Undo);
    }

    let mut core = self::core("spk_1");
    split(&mut core, 10, None);
    let (job, _) = check(&mut core).unwrap();
    core.cancel_job(&Id16(job.to_string()));
    core.finish_job(job, None);
    let (job, _) = check(&mut core).unwrap();
    // 判定の間に決めた話者は残す。
    assign(&mut core, 3, 0);
    hear(&mut core, spoken(15, 0.0, "a"));
    hear(&mut core, spoken(15, 4.0, "b"));
    hear(&mut core, spoken(10, 8.0, "b"));
    hear(&mut core, spoken(10, 11.0, "b"));
    core.finish_job(job, None);
    assert_eq!(speakers(&core)[2..], ["話者2", "話者1"]);
}

#[test]
fn 話者を替える改段落では_元の話者と聞こえても替えたままにする() {
    for (label, expected) in [("a", "-"), ("b", "話者2")] {
        let mut core = core("spk_1");
        let first = Id16(core.speakers()[0].id.to_string());
        let speakers_of_break = BreakSpeakers {
            before: Some(first),
            after: None,
            following: Vec::new(),
        };
        split(&mut core, 10, Some(speakers_of_break));
        let (job, _) = check(&mut core).unwrap();
        hear(&mut core, spoken(15, 0.0, "a"));
        hear(&mut core, spoken(15, 4.0, "b"));
        hear(&mut core, spoken(10, 8.0, "a"));
        hear(&mut core, spoken(10, 11.0, label));
        core.finish_job(job, None);
        assert_eq!(speakers(&core)[2..], ["話者1", expected]);
    }
}

#[test]
fn 短い側は判定に使わず_話者識別を切った文書では行わない() {
    let mut core = core("spk_1");
    split(&mut core, 17, None);
    // 後ろは 0.6 秒しか無い。
    assert_eq!(check(&mut core).unwrap().1, [3, 3, 3]);

    let mut core = self::core("spk_1");
    let off = Command::SetProjectAsrSetting {
        setting: ProjectAsrSetting::Speakers,
        value: Some(false),
    };
    assert_eq!(core.execute(&off).0, CommandResult::Accepted);
    split(&mut core, 10, None);
    assert_eq!(check(&mut core), None);
}
