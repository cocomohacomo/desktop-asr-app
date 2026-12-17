//! TYPE-002: 契約の u64 は JavaScript の number で正確に表せる範囲だけを送受する。

use contract::wire::MAX_SAFE_INTEGER;
use contract::{Command, CoreEvent, Id16, Progress, SamplePos};
use serde_json::json;

const SAFE: u64 = MAX_SAFE_INTEGER; // 2^53 - 1
const UNSAFE: u64 = 1 << 53;

#[test]
fn 上限ちょうどは往復でき_それを超えると送るときに誤りになる() {
    let ok = CoreEvent::FinalCommitted {
        doc_revision: SAFE,
        segment_ids: vec![],
    };
    let text = serde_json::to_string(&ok).unwrap();
    assert!(text.contains("9007199254740991"));
    assert_eq!(serde_json::from_str::<CoreEvent>(&text).unwrap(), ok);

    for value in [UNSAFE, u64::MAX] {
        let too_big = CoreEvent::FinalCommitted {
            doc_revision: value,
            segment_ids: vec![],
        };
        let error = serde_json::to_string(&too_big).unwrap_err().to_string();
        assert!(error.contains("JavaScript"), "{error}");
        assert!(serde_json::to_string(&SamplePos(value)).is_err());
        assert!(
            serde_json::to_string(&Progress::Determinate {
                done: 0,
                total: value
            })
            .is_err()
        );
    }
    assert_eq!(
        serde_json::to_string(&SamplePos(SAFE)).unwrap(),
        SAFE.to_string()
    );
}

#[test]
fn 上限を超える整数_小数_負の数は受け取らない() {
    let command = |to: serde_json::Value| {
        serde_json::from_value::<Command>(json!({
            "type": "MoveSegmentBoundary",
            "baseDocRevision": 1,
            "segmentId": "s000000000000001",
            "to": to,
        }))
    };
    assert_eq!(
        command(json!(SAFE)).unwrap(),
        Command::MoveSegmentBoundary {
            base_doc_revision: 1,
            segment_id: Id16("s000000000000001".into()),
            to: SamplePos(SAFE),
        }
    );
    for bad in [json!(UNSAFE), json!(u64::MAX), json!(1.5), json!(-1)] {
        assert!(command(bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn 省略可能な整数はnullと値の両方を扱い_上限を超える値は拒否する() {
    use contract::{AudioInspectionView, AudioVerdict};
    let view = AudioInspectionView {
        path: "a.wav".into(),
        file_name: "a.wav".into(),
        verdict: AudioVerdict::Supported,
        format: None,
        sample_rate: None,
        channels: None,
        frames: None,
        size_bytes: Some(SAFE),
        message: None,
    };
    let mut value = serde_json::to_value(&view).unwrap();
    assert_eq!(value["frames"], serde_json::Value::Null);
    assert_eq!(
        serde_json::from_value::<AudioInspectionView>(value.clone()).unwrap(),
        view
    );
    value["frames"] = json!(UNSAFE);
    assert!(serde_json::from_value::<AudioInspectionView>(value).is_err());
    let too_big = AudioInspectionView {
        frames: Some(UNSAFE),
        ..view
    };
    assert!(serde_json::to_string(&too_big).is_err());
}
