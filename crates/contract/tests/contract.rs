//! 契約のJSON形状と、生成済み TypeScript の鮮度。

use std::fs;
use std::path::{Path, PathBuf};

use contract::{
    AsrRecoveryCandidateView, AssignSpeakerTarget, Command, CommandResult, CoreEvent, Id16,
    Progress, RejectCode, SamplePos, StreamEvent, TextOp, TextPos,
};
use serde_json::json;

#[test]
fn コマンドはtypeタグとキャメルケースの項目で表す() {
    let command = Command::AssignSpeaker {
        base_doc_revision: 3,
        target: AssignSpeakerTarget::SpanAt {
            at: TextPos {
                segment_id: Id16::from("s000000000000001"),
                offset: 2,
            },
        },
        speaker_id: None,
    };
    assert_eq!(
        serde_json::to_value(&command).unwrap(),
        json!({
            "type": "AssignSpeaker",
            "baseDocRevision": 3,
            "target": { "kind": "spanAt", "at": { "segmentId": "s000000000000001", "offset": 2 } },
            "speakerId": null
        })
    );
    let parsed: Command = serde_json::from_value(json!({
        "type": "CommitSegmentEdit",
        "baseDocRevision": 1,
        "ops": [{ "kind": "insert", "at": { "segmentId": "s000000000000001", "offset": 0 }, "text": "あ" }]
    }))
    .unwrap();
    assert!(
        matches!(parsed, Command::CommitSegmentEdit { ops, .. } if matches!(ops[0], TextOp::Insert { .. }))
    );
}

#[test]
fn asr_restart_recovery_command_and_candidate_event_shape() {
    let command = Command::RecoverAsrJournal {
        journal_id: "0123456789abcdef0123456789abcdef".into(),
    };
    assert_eq!(
        serde_json::to_value(command).unwrap(),
        json!({
            "type": "RecoverAsrJournal",
            "journalId": "0123456789abcdef0123456789abcdef"
        })
    );
    assert_eq!(
        serde_json::to_value(Command::RefreshAsrRecoveryCandidates).unwrap(),
        json!({ "type": "RefreshAsrRecoveryCandidates" })
    );

    let event = CoreEvent::AsrRecoveryCandidatesChanged {
        candidates: vec![AsrRecoveryCandidateView {
            journal_id: "0123456789abcdef0123456789abcdef".into(),
            job_id: "job0000000000001".into(),
            generation: 7,
            lifecycle: contract::RecoveryLifecycleView::Active,
        }],
    };
    assert_eq!(
        serde_json::to_value(event).unwrap(),
        json!({
            "type": "AsrRecoveryCandidatesChanged",
            "candidates": [{
                "journalId": "0123456789abcdef0123456789abcdef",
                "jobId": "job0000000000001",
                "generation": 7,
                "lifecycle": "active"
            }]
        })
    );
    // TYPE-001: lifecycle は決まった値だけ。未知の値は読み込みで拒否する。
    for (value, wire) in [
        (contract::RecoveryLifecycleView::Active, "active"),
        (contract::RecoveryLifecycleView::Interrupted, "interrupted"),
        (contract::RecoveryLifecycleView::Completed, "completed"),
        (contract::RecoveryLifecycleView::Cancelled, "cancelled"),
    ] {
        assert_eq!(serde_json::to_value(value).unwrap(), json!(wire));
        assert_eq!(
            serde_json::from_value::<contract::RecoveryLifecycleView>(json!(wire)).unwrap(),
            value
        );
    }
    assert!(serde_json::from_value::<contract::RecoveryLifecycleView>(json!("paused")).is_err());
}

#[test]
fn 結果と進捗と拒否理由の形() {
    assert_eq!(
        serde_json::to_value(CommandResult::Accepted).unwrap(),
        json!({ "status": "accepted" })
    );
    assert_eq!(
        serde_json::to_value(CommandResult::rejected(RejectCode::StaleRevision, "古い版")).unwrap(),
        json!({ "status": "rejected", "code": "StaleRevision", "message": "古い版" })
    );
    assert_eq!(
        serde_json::to_value(Progress::Determinate { done: 1, total: 4 }).unwrap(),
        json!({ "kind": "determinate", "done": 1, "total": 4 })
    );
}

#[test]
fn イベントとストリームの形() {
    let event = CoreEvent::UndoStateChanged {
        can_undo: true,
        can_redo: false,
        undo_label: Some("本文編集".into()),
        redo_label: None,
    };
    assert_eq!(
        serde_json::to_value(&event).unwrap(),
        json!({ "type": "UndoStateChanged", "canUndo": true, "canRedo": false, "undoLabel": "本文編集", "redoLabel": null })
    );
    let stream = StreamEvent::RecordingHead {
        captured_until: SamplePos(48_000),
        persisted_until: SamplePos(32_000),
    };
    assert_eq!(
        serde_json::to_value(&stream).unwrap(),
        json!({ "type": "RecordingHead", "capturedUntil": 48000, "persistedUntil": 32000 })
    );
}

fn read_dir_sorted(dir: &Path) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{} を読めません: {e}", dir.display()))
        .map(|e| {
            let path = e.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            // Windows の autocrlf でも比較できるよう改行をそろえる
            (
                name,
                fs::read_to_string(&path).unwrap().replace("\r\n", "\n"),
            )
        })
        .collect();
    files.sort();
    files
}

#[test]
fn 生成済みのtypescriptが契約と一致する() {
    let committed =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/contract-ts/src/generated");
    let fresh = std::env::temp_dir().join(format!("contract-ts-{}", std::process::id()));
    contract::export_typescript(&fresh).unwrap();
    let (expected, actual) = (read_dir_sorted(&fresh), read_dir_sorted(&committed));
    fs::remove_dir_all(&fresh).ok();

    let names = |v: &[(String, String)]| v.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    assert_eq!(
        names(&actual),
        names(&expected),
        "型の増減があります。`cargo run -p contract --bin export-ts` で再生成してください"
    );
    for ((name, a), (_, e)) in actual.iter().zip(&expected) {
        assert_eq!(
            a, e,
            "{name} が古いです。`cargo run -p contract --bin export-ts` で再生成してください"
        );
    }
}
