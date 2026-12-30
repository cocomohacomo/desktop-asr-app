//! アクターの声紋ストアの操作（専用スレッドで 1 つずつ）。

use messages::tr;
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::thread::{self};

use contract::{Command, CommandResult, CoreEvent, RejectCode};

use super::{Actor, Message, engine};
use crate::voiceprint::{VoiceprintOp, VoiceprintService, Voiceprints, run_op};

impl Actor {
    /// 声紋ストアの操作（専用スレッドで 1 つずつ）。
    pub(super) fn execute_voiceprint(
        &mut self,
        command: &Command,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let outcome = match command {
            Command::RefreshVoiceprints => self.core.refresh_voiceprints(),
            Command::EnrollVoiceprint {
                profile_id,
                display_name,
                from,
                to,
            } => self
                .core
                .enroll_voiceprint(profile_id.as_deref(), display_name, *from, *to),
            Command::RenameVoiceprint {
                profile_id,
                display_name,
            } => self.core.rename_voiceprint(profile_id, display_name),
            Command::SetVoiceprintActive { profile_id, active } => {
                self.core.set_voiceprint_active(profile_id, *active)
            }
            Command::DeleteVoiceprint { profile_id } => self.core.delete_voiceprint(profile_id),
            Command::BackupVoiceprints { passphrase } => {
                self.core.backup_voiceprints(passphrase.as_deref())
            }
            Command::RestoreVoiceprints {
                backup_id,
                path,
                passphrase,
            } => self.core.restore_voiceprints(
                backup_id.as_deref(),
                path.as_deref(),
                passphrase.as_deref(),
            ),
            _ => return self.core.execute(command),
        };
        self.voiceprint_op(outcome)
    }

    /// 声紋ストアの専用スレッドを起こし、最初の読み込みを頼む。
    pub(super) fn attach_voiceprints(
        &mut self,
        service: VoiceprintService,
        data_dir: Option<&Path>,
    ) -> Vec<CoreEvent> {
        // 前のスレッドは送り口を捨てると、受け付け済みの操作を終えてから止まる。
        self.voiceprints = None;
        let store = match service {
            VoiceprintService::Store(store) => store,
            VoiceprintService::Unavailable(reason) => {
                return self.core.voiceprints_attached(Some(reason));
            }
        };
        // バックアップの置き場（作れなければバックアップなしで動かし、理由を出す）。
        let mut events = Vec::new();
        let backups = data_dir.and_then(|dir| {
            crate::voiceprint_backup::VoiceprintBackups::open(
                &dir.join("backups").join("voiceprints"),
            )
            .inspect_err(|reason| {
                events.push(CoreEvent::Notice {
                    level: contract::NoticeLevel::Warning,
                    code: "voiceprintBackupFailed".into(),
                    message: reason.clone(),
                });
            })
            .ok()
        });
        match spawn_voiceprints(
            store,
            self.engine.shared.clone(),
            self.sender.clone(),
            backups,
        ) {
            Ok(ops) => {
                events.extend(self.core.voiceprints_attached(None));
                let _ = ops.send(VoiceprintOp::Refresh);
                self.voiceprints = Some(ops);
                events
            }
            Err(e) => self
                .core
                .voiceprints_attached(Some(tr!("appActorVoiceprints.attachVoiceprints", e = e))),
        }
    }

    pub(super) fn voiceprint_op(
        &mut self,
        outcome: Result<(VoiceprintOp, Vec<CoreEvent>), CommandResult>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let (op, events) = match outcome {
            Ok(started) => started,
            Err(rejected) => return (rejected, Vec::new()),
        };
        let sent = self
            .voiceprints
            .as_ref()
            .is_some_and(|ops| ops.send(op).is_ok());
        if sent {
            (CommandResult::Accepted, events)
        } else {
            let events = self
                .core
                .voiceprints_attached(Some(tr!("appActorVoiceprints.voiceprintOp").into()));
            (
                CommandResult::rejected(
                    RejectCode::FeatureUnavailable,
                    tr!("appActorVoiceprints.voiceprintOp2"),
                ),
                events,
            )
        }
    }
}

/// 声紋ストアの専用スレッド。操作を 1 つずつ行い、結果をアクターへ返す。
/// ロック待ち（最大 10 秒）や話者モデルの読み込みの間も、アクターはコマンドを処理し続ける。
fn spawn_voiceprints(
    mut store: Box<dyn Voiceprints>,
    recognizer: engine::SharedRecognizer,
    sender: Sender<Message>,
    backups: Option<crate::voiceprint_backup::VoiceprintBackups>,
) -> std::io::Result<Sender<VoiceprintOp>> {
    let (ops, receiver) = mpsc::channel::<VoiceprintOp>();
    thread::Builder::new()
        .name("voiceprints".into())
        .spawn(move || {
            for op in receiver {
                let current = recognizer.lock().ok().and_then(|r| r.clone());
                let ctx = crate::voiceprint::OpContext {
                    backups: backups.clone(),
                    recognizer: current.clone(),
                };
                let done = run_op(store.as_mut(), op, &ctx);
                if done.changed()
                    && let Some(recognizer) = current
                {
                    recognizer.reload_voiceprints();
                }
                if sender.send(Message::Voiceprint(Box::new(done))).is_err() {
                    break;
                }
            }
        })?;
    Ok(ops)
}
