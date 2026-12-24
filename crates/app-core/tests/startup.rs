//! 起動の準備をアクターのスレッドで行う（`CoreHandle::prepare`）。
use std::sync::mpsc;
use std::time::Duration;

use app_core::{Core, CoreHandle, EngineAvailability, Prepared, Services};
use contract::{Command, CommandResult, CoreEvent, LiveEngineState};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

fn empty_core() -> Core {
    Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    )
}

#[test]
fn 準備の途中に届いた操作は待たせて_準備した中身で処理する() {
    let handle = CoreHandle::spawn(empty_core());
    let (go, wait) = mpsc::channel::<()>();
    handle.prepare(move || {
        wait.recv().unwrap();
        let (document, speakers) = app_core::demo::document();
        Prepared {
            core: Core::new(document, speakers, Box::new(SequentialIdSource::default())),
            services: Services::default(),
            engine: EngineAvailability::Unavailable("ライブラリがありません".into()),
        }
    });

    // 準備が終わっていなくても、購読の登録はすぐに戻る。
    let (sender, events) = mpsc::channel();
    let id = handle.subscribe_posted(Box::new(move |event| sender.send(event.clone()).is_ok()));
    assert!(id.is_some());
    let stream = handle.subscribe_stream_posted(Box::new(|_| true));
    assert!(stream.is_some() && stream != id);
    // 準備の途中の状態（空の文書）は見せない。
    assert!(events.recv_timeout(Duration::from_millis(100)).is_err());

    std::thread::scope(|scope| {
        let command = scope.spawn(|| handle.execute(Command::GetDocumentSnapshot));
        go.send(()).unwrap();
        assert!(matches!(command.join().unwrap(), CommandResult::Accepted));
    });
    let first: Vec<CoreEvent> = events.try_iter().collect();
    let document = first
        .iter()
        .find_map(|e| match e {
            CoreEvent::DocumentSnapshot { document } => Some(document),
            _ => None,
        })
        .expect("最初に文書全体が届く");
    assert!(!document.segments.is_empty(), "準備した文書が届く");
    assert!(first.iter().any(|e| matches!(
        e,
        CoreEvent::StatusChanged { status } if status.engines.live == LiveEngineState::Error
    )));
    handle.shutdown();
}

#[test]
fn 止めた後の購読は断る() {
    let handle = CoreHandle::spawn(empty_core());
    handle.shutdown();
    assert_eq!(handle.subscribe_posted(Box::new(|_| true)), None);
    assert_eq!(handle.subscribe_stream_posted(Box::new(|_| true)), None);
}
