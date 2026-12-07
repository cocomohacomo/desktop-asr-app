//! ID・時間軸・再認識コンテキストの値型。

use std::cell::RefCell;
use std::collections::HashSet;
use std::time::Duration;

use domain::recognition::{ContextSlot, RecognitionWindow};
use domain::testing::range;
use domain::{
    Generation, Id16, IdSource, RandomIdSource, SamplePosition, SampleRange, SampleRate, SegmentId,
};

#[test]
fn id形式は16文字の英数字小文字() {
    assert!(Id16::is_valid("abcdefghij012345"));
    assert!(!Id16::is_valid("ABCDEFGHIJ012345")); // 大文字不可
    assert!(!Id16::is_valid("abcdefghij01234")); // 15文字
    assert!(!Id16::is_valid("abcdefghij0123456")); // 17文字
    assert!(!Id16::is_valid("abcdefghij01234-"));
    assert!(SegmentId::parse("short").is_none());
    assert_eq!(
        SegmentId::parse("abcdefghij012345").unwrap().as_str(),
        "abcdefghij012345"
    );
}

#[test]
fn 乱数idは形式を満たし重複時に再生成する() {
    let taken = RefCell::new(HashSet::new());
    let rejected = RefCell::new(0);
    let id = RandomIdSource.new_id(&|candidate| {
        if *rejected.borrow() < 3 {
            *rejected.borrow_mut() += 1;
            taken.borrow_mut().insert(candidate);
            return true;
        }
        taken.borrow().contains(&candidate)
    });
    assert!(Id16::is_valid(id.as_str()));
    assert!(!taken.borrow().contains(&id));
    assert_eq!(*rejected.borrow(), 3);
}

#[test]
fn 世代は単調増加する() {
    let g = Generation::INITIAL;
    assert!(g.next() > g);
    assert_eq!(g.next().next(), Generation(2));
}

#[test]
fn 範囲は開始より後の終了を必須とする() {
    assert!(SampleRange::new(10, 10).is_none());
    assert!(SampleRange::new(10, 5).is_none());
    assert_eq!(range(3, 10).len(), 7);
}

#[test]
fn 交差判定は半開区間() {
    for (a0, a1, b0, b1, expected) in [
        (0, 10, 5, 15, true),
        (0, 10, 10, 20, false),
        (0, 10, 2, 3, true),
        (5, 15, 0, 10, true),
    ] {
        assert_eq!(range(a0, a1).intersects(&range(b0, b1)), expected);
        assert_eq!(range(b0, b1).intersects(&range(a0, a1)), expected);
    }
    // 接するだけでは交差しない
    assert!(!range(0, 10).contains(SamplePosition(10)));
}

#[test]
fn 経過時間はサンプル位置からの派生値() {
    let rate = SampleRate::new(16_000).unwrap();
    assert_eq!(
        rate.to_elapsed(SamplePosition(19_744)),
        Duration::from_millis(1_234)
    );
    assert_eq!(
        rate.from_elapsed(Duration::from_millis(1_234)),
        SamplePosition(19_744)
    );
    assert!(SampleRate::new(0).is_none());
}

#[test]
fn 長時間音声でも桁あふれしない() {
    let rate = SampleRate::new(192_000).unwrap();
    let hundred_hours = SamplePosition(192_000 * 3600 * 100);
    assert_eq!(
        rate.to_elapsed(hundred_hours),
        Duration::from_secs(3600 * 100)
    );
}

#[test]
fn 音声先頭ではnull_chunkが前区間になりasr入力に含まれない() {
    let window = RecognitionWindow::new(
        ContextSlot::Null,
        range(0, 100),
        ContextSlot::Audio(range(100, 200)),
    )
    .unwrap();
    assert!(!window.before().has_audio());
    assert_eq!(window.input_range(), range(0, 200));
}

#[test]
fn 前後区間は対象区間に接している必要がある() {
    assert!(
        RecognitionWindow::new(
            ContextSlot::Audio(range(0, 90)),
            range(100, 200),
            ContextSlot::Null
        )
        .is_none()
    );
    assert!(
        RecognitionWindow::new(
            ContextSlot::Null,
            range(100, 200),
            ContextSlot::Audio(range(210, 300))
        )
        .is_none()
    );
}
