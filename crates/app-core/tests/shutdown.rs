//! アプリの終了時の明示的な停止（`CoreHandle::shutdown`）。
use app_core::{Core, CoreHandle};
use contract::{Command, CommandResult, RejectCode};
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
fn 明示的に止めると以後のコマンドを断り_二度止めても待たない() {
    let handle = CoreHandle::spawn(empty_core());
    handle.shutdown();
    handle.shutdown();
    let result = handle.execute(Command::GetDocumentSnapshot);
    assert!(matches!(
        result,
        CommandResult::Rejected {
            code: RejectCode::InvariantViolation,
            ..
        }
    ));
    // Drop でも二重に止めない。
    drop(handle);
}
