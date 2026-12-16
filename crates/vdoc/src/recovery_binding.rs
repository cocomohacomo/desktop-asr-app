//! Durable ownership and lifecycle bindings for restart-time ASR journal recovery.
//!
//! Bindings live in project.json so they are committed atomically with the document
//! and applied-event cursors. Unknown schema versions are retained as opaque JSON.

use domain::Id16;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{VdocError, VdocErrorKind, VdocResult};
use crate::read::Preserved;

const KEY: &str = "asrJournalRecoveryBindings";
const VERSION: u32 = 1;
const MAX_BINDINGS: usize = 128;
const ID_LEN: usize = 32;

/// Durable lifecycle of the recognition job which owns a journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RecoveryLifecycle {
    Active,
    Completed,
    Cancelled,
    Interrupted,
}

/// Whether recovered events may be appended or would replace existing recognition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RecoveryReplayPolicy {
    AppendOnly,
    ReplaceExisting,
}

/// Versioned, snapshot-bound identity and terminal boundary for one ASR journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalRecoveryBinding {
    pub schema_version: u32,
    pub journal_id: String,
    pub project_id: String,
    pub job_id: String,
    pub generation: u64,
    pub session_id: String,
    pub document_revision: String,
    /// Semantic content epoch captured when this recognition job was durably started.
    /// Missing values are legacy and are never eligible for restart replay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_epoch: Option<String>,
    pub lifecycle: RecoveryLifecycle,
    pub replay_policy: RecoveryReplayPolicy,
    /// Completed/Cancelled: terminal marker sequence. Interrupted: frozen last record
    /// sequence, which may be either a terminal marker or the final event after a crash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_sequence: Option<u64>,
}

/// Inputs used to construct a validated journal recovery binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalRecoveryBindingInput {
    pub journal_id: String,
    pub project_id: String,
    pub job_id: String,
    pub generation: u64,
    pub session_id: String,
    pub document_revision: String,
    pub lifecycle: RecoveryLifecycle,
    pub replay_policy: RecoveryReplayPolicy,
    pub terminal_sequence: Option<u64>,
}

impl JournalRecoveryBinding {
    pub fn new(input: JournalRecoveryBindingInput) -> VdocResult<Self> {
        let binding = Self {
            schema_version: VERSION,
            journal_id: input.journal_id,
            project_id: input.project_id,
            job_id: input.job_id,
            generation: input.generation,
            session_id: input.session_id,
            document_revision: input.document_revision,
            content_epoch: None,
            lifecycle: input.lifecycle,
            replay_policy: input.replay_policy,
            terminal_sequence: input.terminal_sequence,
        };
        binding.validate()?;
        Ok(binding)
    }

    /// Attach the exact durable content epoch captured by Core at recognition start.
    #[must_use]
    pub fn with_content_epoch(mut self, epoch: Id16) -> Self {
        self.content_epoch = Some(epoch.to_string());
        self
    }

    fn validate(&self) -> VdocResult<()> {
        let invalid = |message: &str| {
            VdocError::new(
                VdocErrorKind::Schema,
                format!("ASR recovery binding is invalid: {message}"),
            )
        };
        if self.schema_version != VERSION {
            return Err(invalid("unsupported schema version"));
        }
        if !is_hex_id(&self.journal_id) || !is_hex_id(&self.session_id) {
            return Err(invalid(
                "journal and session IDs must be 32 lowercase hexadecimal characters",
            ));
        }
        for (name, value) in [
            ("project ID", self.project_id.as_str()),
            ("job ID", self.job_id.as_str()),
            ("document revision", self.document_revision.as_str()),
        ] {
            if Id16::parse(value).is_none() {
                return Err(invalid(name));
            }
        }
        if self
            .content_epoch
            .as_deref()
            .is_some_and(|value| Id16::parse(value).is_none())
        {
            return Err(invalid("content epoch"));
        }
        if self.generation == 0 {
            return Err(invalid("generation must be greater than zero"));
        }
        if self.terminal_sequence == Some(0) {
            return Err(invalid("terminal sequence must be greater than zero"));
        }
        match (self.lifecycle, self.terminal_sequence) {
            (RecoveryLifecycle::Active, Some(_)) => {
                return Err(invalid("active binding cannot have a terminal sequence"));
            }
            (RecoveryLifecycle::Active, None) | (_, Some(_)) => {}
            (_, None) => return Err(invalid("terminal lifecycle requires a terminal sequence")),
        }
        Ok(())
    }
}

fn is_hex_id(value: &str) -> bool {
    value.len() == ID_LEN
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Validate known schema versions while leaving future versions opaque and untouched.
pub(crate) fn validate_project_extra(extra: &Map<String, Value>) -> VdocResult<()> {
    let _ = decode(extra)?;
    Ok(())
}

/// Reject a binding that claims ownership by a different project than the containing snapshot.
pub(crate) fn validate_project_identity(
    extra: &Map<String, Value>,
    project_id: &str,
) -> VdocResult<()> {
    for binding in decode(extra)? {
        if binding.project_id != project_id {
            return Err(VdocError::new(
                VdocErrorKind::Reference,
                "ASR recovery binding belongs to a different project.",
            ));
        }
    }
    Ok(())
}

fn raw_bindings(extra: &Map<String, Value>) -> VdocResult<Vec<Value>> {
    match extra.get(KEY) {
        None => Ok(Vec::new()),
        Some(Value::Array(values)) if values.len() <= MAX_BINDINGS => Ok(values.clone()),
        Some(Value::Array(_)) => Err(VdocError::new(
            VdocErrorKind::Unsafe,
            "Too many ASR journal recovery bindings in project metadata.",
        )),
        Some(_) => Err(VdocError::new(
            VdocErrorKind::Schema,
            "ASR journal recovery bindings must be an array.",
        )),
    }
}

fn decode(extra: &Map<String, Value>) -> VdocResult<Vec<JournalRecoveryBinding>> {
    let raw = raw_bindings(extra)?;
    let mut known = Vec::new();
    let mut ids = std::collections::HashSet::new();
    for value in raw {
        let Some(version) = value.get("schemaVersion").and_then(Value::as_u64) else {
            return Err(VdocError::new(
                VdocErrorKind::Schema,
                "ASR recovery binding has no valid schemaVersion.",
            ));
        };
        if version != u64::from(VERSION) {
            continue;
        }
        let binding: JournalRecoveryBinding = serde_json::from_value(value).map_err(|error| {
            VdocError::new(
                VdocErrorKind::Schema,
                format!("ASR recovery binding metadata is invalid: {error}"),
            )
        })?;
        binding.validate()?;
        if !ids.insert(binding.journal_id.clone()) {
            return Err(VdocError::new(
                VdocErrorKind::Schema,
                "Duplicate ASR journal recovery binding ID.",
            ));
        }
        known.push(binding);
    }
    Ok(known)
}

impl Preserved {
    /// Return validated bindings for schema versions understood by this application.
    /// Unknown future versions remain preserved in project.json but are not actionable.
    pub fn journal_recovery_bindings(&self) -> VdocResult<Vec<JournalRecoveryBinding>> {
        decode(&self.project_extra)
    }

    /// Insert a binding or perform the sole supported lifecycle transition: active to terminal.
    /// Immutable ownership fields cannot be rebound to another project/job/session/revision.
    pub fn upsert_journal_recovery_binding(
        &mut self,
        binding: JournalRecoveryBinding,
    ) -> VdocResult<()> {
        binding.validate()?;
        let mut raw = raw_bindings(&self.project_extra)?;
        let known = decode(&self.project_extra)?;
        if let Some(existing) = known
            .iter()
            .find(|item| item.journal_id == binding.journal_id)
        {
            let same_owner = existing.project_id == binding.project_id
                && existing.job_id == binding.job_id
                && existing.generation == binding.generation
                && existing.session_id == binding.session_id
                && existing.document_revision == binding.document_revision
                && existing.content_epoch == binding.content_epoch
                && existing.replay_policy == binding.replay_policy;
            if !same_owner {
                return Err(VdocError::new(
                    VdocErrorKind::Reference,
                    "ASR recovery binding ownership is immutable.",
                ));
            }
            let allowed = existing == &binding
                || (existing.lifecycle == RecoveryLifecycle::Active
                    && binding.lifecycle != RecoveryLifecycle::Active);
            if !allowed {
                return Err(VdocError::new(
                    VdocErrorKind::Reference,
                    "Invalid ASR recovery lifecycle transition.",
                ));
            }
            let index = raw
                .iter()
                .position(|value| {
                    value.get("journalId").and_then(Value::as_str)
                        == Some(binding.journal_id.as_str())
                        && value.get("schemaVersion").and_then(Value::as_u64)
                            == Some(u64::from(VERSION))
                })
                .ok_or_else(|| {
                    VdocError::new(VdocErrorKind::Schema, "ASR recovery binding disappeared.")
                })?;
            raw[index] = serde_json::to_value(binding).map_err(|error| {
                VdocError::new(
                    VdocErrorKind::Schema,
                    format!("Could not encode ASR recovery binding: {error}"),
                )
            })?;
        } else {
            if raw.len() >= MAX_BINDINGS {
                return Err(VdocError::new(
                    VdocErrorKind::Unsafe,
                    "Too many ASR journal recovery bindings in project metadata.",
                ));
            }
            raw.push(serde_json::to_value(binding).map_err(|error| {
                VdocError::new(
                    VdocErrorKind::Schema,
                    format!("Could not encode ASR recovery binding: {error}"),
                )
            })?);
        }
        self.project_extra.insert(KEY.to_owned(), Value::Array(raw));
        Ok(())
    }

    /// Roll back an uncommitted terminal transition after its snapshot save failed.
    /// This is intentionally narrower than a general lifecycle transition API.
    pub fn restore_active_journal_recovery_binding(
        &mut self,
        journal_id: &str,
        terminal_sequence: u64,
    ) -> VdocResult<bool> {
        let mut raw = raw_bindings(&self.project_extra)?;
        let known = decode(&self.project_extra)?;
        let Some(existing) = known.iter().find(|item| item.journal_id == journal_id) else {
            return Ok(false);
        };
        if !matches!(
            existing.lifecycle,
            RecoveryLifecycle::Completed
                | RecoveryLifecycle::Cancelled
                | RecoveryLifecycle::Interrupted
        ) || existing.terminal_sequence != Some(terminal_sequence)
        {
            return Ok(false);
        }
        let index = raw
            .iter()
            .position(|value| {
                value.get("journalId").and_then(Value::as_str) == Some(journal_id)
                    && value.get("schemaVersion").and_then(Value::as_u64)
                        == Some(u64::from(VERSION))
            })
            .ok_or_else(|| {
                VdocError::new(VdocErrorKind::Schema, "ASR recovery binding disappeared.")
            })?;
        let mut restored = existing.clone();
        restored.lifecycle = RecoveryLifecycle::Active;
        restored.terminal_sequence = None;
        raw[index] = serde_json::to_value(restored).map_err(|error| {
            VdocError::new(
                VdocErrorKind::Schema,
                format!("Could not restore active ASR recovery binding: {error}"),
            )
        })?;
        self.project_extra.insert(KEY.to_owned(), Value::Array(raw));
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(
        lifecycle: RecoveryLifecycle,
        terminal_sequence: Option<u64>,
    ) -> JournalRecoveryBinding {
        JournalRecoveryBinding::new(JournalRecoveryBindingInput {
            journal_id: "0123456789abcdef0123456789abcdef".into(),
            project_id: "p00000000000000a".into(),
            job_id: "j00000000000000b".into(),
            generation: 1,
            session_id: "fedcba9876543210fedcba9876543210".into(),
            document_revision: "r000000000000001".into(),
            lifecycle,
            replay_policy: RecoveryReplayPolicy::AppendOnly,
            terminal_sequence,
        })
        .unwrap()
    }

    #[test]
    fn binding_round_trips_and_preserves_unknown_project_metadata() {
        let mut preserved = Preserved::default();
        preserved
            .project_extra
            .insert("custom".into(), serde_json::json!({"keep": true}));
        preserved
            .upsert_journal_recovery_binding(binding(RecoveryLifecycle::Active, None))
            .unwrap();
        let reopened = Preserved {
            project_extra: preserved.project_extra.clone(),
            ..Preserved::default()
        };
        assert_eq!(
            reopened.journal_recovery_bindings().unwrap(),
            vec![binding(RecoveryLifecycle::Active, None)]
        );
        assert_eq!(
            reopened.project_extra.get("custom"),
            Some(&serde_json::json!({"keep": true}))
        );
    }

    #[test]
    fn active_binding_can_close_once_but_terminal_binding_cannot_change() {
        let mut preserved = Preserved::default();
        preserved
            .upsert_journal_recovery_binding(binding(RecoveryLifecycle::Active, None))
            .unwrap();
        let completed = binding(RecoveryLifecycle::Completed, Some(7));
        preserved
            .upsert_journal_recovery_binding(completed.clone())
            .unwrap();
        assert!(
            preserved
                .upsert_journal_recovery_binding(binding(RecoveryLifecycle::Interrupted, Some(7)))
                .is_err()
        );
        assert_eq!(
            preserved.journal_recovery_bindings().unwrap(),
            vec![completed]
        );
    }

    #[test]
    fn failed_terminal_save_can_restore_exact_binding_to_active() {
        let mut preserved = Preserved::default();
        preserved
            .upsert_journal_recovery_binding(binding(RecoveryLifecycle::Active, None))
            .unwrap();
        preserved
            .upsert_journal_recovery_binding(binding(RecoveryLifecycle::Completed, Some(7)))
            .unwrap();
        assert!(
            preserved
                .restore_active_journal_recovery_binding("0123456789abcdef0123456789abcdef", 7)
                .unwrap()
        );
        assert_eq!(
            preserved.journal_recovery_bindings().unwrap(),
            vec![binding(RecoveryLifecycle::Active, None)]
        );
        assert!(
            !preserved
                .restore_active_journal_recovery_binding("0123456789abcdef0123456789abcdef", 7)
                .unwrap()
        );
    }

    #[test]
    fn failed_cancelled_terminal_save_can_restore_exact_binding_to_active() {
        let mut preserved = Preserved::default();
        preserved
            .upsert_journal_recovery_binding(binding(RecoveryLifecycle::Active, None))
            .unwrap();
        preserved
            .upsert_journal_recovery_binding(binding(RecoveryLifecycle::Cancelled, Some(7)))
            .unwrap();
        assert!(
            preserved
                .restore_active_journal_recovery_binding("0123456789abcdef0123456789abcdef", 7)
                .unwrap()
        );
        assert_eq!(
            preserved.journal_recovery_bindings().unwrap(),
            vec![binding(RecoveryLifecycle::Active, None)]
        );
    }

    #[test]
    fn rejects_duplicate_ids_invalid_generation_and_invalid_terminal_state() {
        let mut preserved = Preserved::default();
        let active = binding(RecoveryLifecycle::Active, None);
        preserved
            .upsert_journal_recovery_binding(active.clone())
            .unwrap();
        let mut duplicate = active.clone();
        duplicate.job_id = "j00000000000000c".into();
        assert!(
            preserved
                .upsert_journal_recovery_binding(duplicate)
                .is_err()
        );
        assert!(
            JournalRecoveryBinding::new(JournalRecoveryBindingInput {
                journal_id: active.journal_id.clone(),
                project_id: active.project_id.clone(),
                job_id: active.job_id.clone(),
                generation: 0,
                session_id: active.session_id.clone(),
                document_revision: active.document_revision.clone(),
                lifecycle: RecoveryLifecycle::Active,
                replay_policy: RecoveryReplayPolicy::AppendOnly,
                terminal_sequence: None,
            })
            .is_err()
        );
        assert!(
            JournalRecoveryBinding::new(JournalRecoveryBindingInput {
                journal_id: active.journal_id,
                project_id: active.project_id,
                job_id: active.job_id,
                generation: 1,
                session_id: active.session_id,
                document_revision: active.document_revision,
                lifecycle: RecoveryLifecycle::Completed,
                replay_policy: RecoveryReplayPolicy::AppendOnly,
                terminal_sequence: None,
            })
            .is_err()
        );
    }

    #[test]
    fn content_epoch_is_optional_for_legacy_bindings_and_immutable_when_present() {
        let epoch = Id16::parse("aaaaaaaaaaaaaaaa").unwrap();
        let mut active = binding(RecoveryLifecycle::Active, None).with_content_epoch(epoch);
        assert_eq!(active.content_epoch.as_deref(), Some("aaaaaaaaaaaaaaaa"));

        let mut preserved = Preserved::default();
        preserved
            .upsert_journal_recovery_binding(active.clone())
            .unwrap();

        let mut changed_epoch = active.clone();
        changed_epoch.content_epoch = Some("bbbbbbbbbbbbbbbb".into());
        assert!(
            preserved
                .upsert_journal_recovery_binding(changed_epoch)
                .is_err()
        );

        active.content_epoch = Some("invalid".into());
        assert!(active.validate().is_err());

        let legacy = binding(RecoveryLifecycle::Active, None);
        assert_eq!(legacy.content_epoch, None);
    }

    #[test]
    fn terminal_transition_preserves_the_captured_content_epoch() {
        let epoch = Id16::parse("aaaaaaaaaaaaaaaa").unwrap();
        let active = binding(RecoveryLifecycle::Active, None).with_content_epoch(epoch);
        let mut preserved = Preserved::default();
        preserved
            .upsert_journal_recovery_binding(active.clone())
            .unwrap();

        let mut terminal = active;
        terminal.lifecycle = RecoveryLifecycle::Completed;
        terminal.terminal_sequence = Some(12);
        preserved.upsert_journal_recovery_binding(terminal).unwrap();

        let stored = preserved.journal_recovery_bindings().unwrap();
        assert_eq!(stored[0].content_epoch.as_deref(), Some("aaaaaaaaaaaaaaaa"));
        assert_eq!(stored[0].terminal_sequence, Some(12));
    }

    #[test]
    fn unknown_future_schema_version_is_preserved_but_not_actionable() {
        let mut preserved = Preserved::default();
        let future = serde_json::json!({"schemaVersion": 2, "journalId": "future"});
        preserved
            .project_extra
            .insert(KEY.into(), Value::Array(vec![future.clone()]));
        assert_eq!(preserved.journal_recovery_bindings().unwrap(), Vec::new());
        preserved
            .upsert_journal_recovery_binding(binding(RecoveryLifecycle::Active, None))
            .unwrap();
        assert!(
            preserved.project_extra[KEY]
                .as_array()
                .unwrap()
                .contains(&future)
        );
    }
}
