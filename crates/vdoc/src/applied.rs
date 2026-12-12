//! Durable ASR journal application cursors stored inside project.json.
//!
//! The cursor metadata shares the atomic .vdoc replacement with the document snapshot.
//! Live Actor cursors are merged forward when an older immutable save snapshot completes.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{VdocError, VdocErrorKind, VdocResult};
use crate::read::Preserved;

const APPLIED_CURSORS_KEY: &str = "asrAppliedCursors";
const MAX_JOURNALS: usize = 128;
const JOURNAL_ID_LEN: usize = 32;

/// A journal's highest contiguous sequence committed with the project snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedEventCursor {
    pub journal_id: String,
    pub sequence: u64,
}

impl AppliedEventCursor {
    fn validate(&self) -> VdocResult<()> {
        if self.journal_id.len() != JOURNAL_ID_LEN
            || !self
                .journal_id
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(VdocError::new(
                VdocErrorKind::Schema,
                "ASR journal ID must be 32 lowercase hexadecimal characters.",
            ));
        }
        if self.sequence == 0 {
            return Err(VdocError::new(
                VdocErrorKind::Schema,
                "ASR applied cursor sequence must be greater than zero.",
            ));
        }
        Ok(())
    }
}

fn decode(extra: &Map<String, Value>) -> VdocResult<Vec<AppliedEventCursor>> {
    let Some(value) = extra.get(APPLIED_CURSORS_KEY) else {
        return Ok(Vec::new());
    };
    let cursors: Vec<AppliedEventCursor> =
        serde_json::from_value(value.clone()).map_err(|error| {
            VdocError::new(
                VdocErrorKind::Schema,
                format!("ASR applied cursor metadata is invalid: {error}"),
            )
        })?;
    if cursors.len() > MAX_JOURNALS {
        return Err(VdocError::new(
            VdocErrorKind::Unsafe,
            "Too many ASR journal cursors in project metadata.",
        ));
    }
    let mut ids = std::collections::HashSet::with_capacity(cursors.len());
    for cursor in &cursors {
        cursor.validate()?;
        if !ids.insert(cursor.journal_id.as_str()) {
            return Err(VdocError::new(
                VdocErrorKind::Schema,
                "Duplicate ASR journal cursor ID.",
            ));
        }
    }
    Ok(cursors)
}

pub(crate) fn validate_project_extra(extra: &Map<String, Value>) -> VdocResult<()> {
    decode(extra).map(drop)
}

impl Preserved {
    /// Return the persisted contiguous cursor for a journal, or zero if unseen.
    pub fn applied_event_sequence(&self, journal_id: &str) -> VdocResult<u64> {
        validate_journal_id(journal_id)?;
        Ok(decode(&self.project_extra)?
            .into_iter()
            .find(|cursor| cursor.journal_id == journal_id)
            .map_or(0, |cursor| cursor.sequence))
    }

    /// Advance a journal cursor by exactly one sequence.
    ///
    /// Returns false for an already-applied sequence (including older replays), true
    /// when the in-memory project metadata was advanced. The caller must save this
    /// metadata in the same `ProjectSnapshot` as the corresponding document mutation.
    /// A gap is rejected so a later event cannot hide a missing Final.
    pub fn advance_applied_event_cursor(
        &mut self,
        journal_id: &str,
        sequence: u64,
    ) -> VdocResult<bool> {
        validate_journal_id(journal_id)?;
        if sequence == 0 {
            return Err(VdocError::new(
                VdocErrorKind::Reference,
                "ASR event sequence zero is reserved.",
            ));
        }

        let mut cursors = decode(&self.project_extra)?;
        if let Some(cursor) = cursors
            .iter_mut()
            .find(|cursor| cursor.journal_id == journal_id)
        {
            if sequence <= cursor.sequence {
                return Ok(false);
            }
            let expected = cursor.sequence.checked_add(1).ok_or_else(|| {
                VdocError::new(VdocErrorKind::Unsafe, "ASR applied cursor overflow.")
            })?;
            if sequence != expected {
                return Err(VdocError::new(
                    VdocErrorKind::Reference,
                    format!("ASR applied cursor gap: expected {expected}, received {sequence}."),
                ));
            }
            cursor.sequence = sequence;
        } else {
            if sequence != 1 {
                return Err(VdocError::new(
                    VdocErrorKind::Reference,
                    format!("First ASR journal sequence must be 1, received {sequence}."),
                ));
            }
            if cursors.len() >= MAX_JOURNALS {
                return Err(VdocError::new(
                    VdocErrorKind::Unsafe,
                    "Too many ASR journal cursors in project metadata.",
                ));
            }
            cursors.push(AppliedEventCursor {
                journal_id: journal_id.to_owned(),
                sequence,
            });
            cursors.sort_by(|left, right| left.journal_id.cmp(&right.journal_id));
        }

        self.project_extra.insert(
            APPLIED_CURSORS_KEY.to_owned(),
            serde_json::to_value(cursors).map_err(|error| {
                VdocError::new(
                    VdocErrorKind::Schema,
                    format!("Could not encode ASR applied cursor metadata: {error}"),
                )
            })?,
        );
        Ok(true)
    }

    /// Merge monotonic ASR cursors from a newer live Core state into an older save snapshot.
    ///
    /// A snapshot may finish after more journaled events have been applied in memory. Its
    /// document is still the correct older snapshot, but its cursor metadata must not roll
    /// back the live cursor that will be checkpointed by the next save.
    pub fn merge_applied_event_cursors_from(&mut self, newer: &Self) -> VdocResult<()> {
        let incoming = decode(&newer.project_extra)?;
        if incoming.is_empty() {
            return Ok(());
        }

        let mut cursors = decode(&self.project_extra)?;
        for incoming_cursor in incoming {
            if let Some(cursor) = cursors
                .iter_mut()
                .find(|cursor| cursor.journal_id == incoming_cursor.journal_id)
            {
                cursor.sequence = cursor.sequence.max(incoming_cursor.sequence);
            } else {
                if cursors.len() >= MAX_JOURNALS {
                    return Err(VdocError::new(
                        VdocErrorKind::Unsafe,
                        "Too many ASR journal cursors in project metadata.",
                    ));
                }
                cursors.push(incoming_cursor);
            }
        }
        cursors.sort_by(|left, right| left.journal_id.cmp(&right.journal_id));
        self.project_extra.insert(
            APPLIED_CURSORS_KEY.to_owned(),
            serde_json::to_value(cursors).map_err(|error| {
                VdocError::new(
                    VdocErrorKind::Schema,
                    format!("Could not encode merged ASR applied cursors: {error}"),
                )
            })?,
        );
        Ok(())
    }
}

fn validate_journal_id(journal_id: &str) -> VdocResult<()> {
    if journal_id.len() != JOURNAL_ID_LEN
        || !journal_id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(VdocError::new(
            VdocErrorKind::Reference,
            "ASR journal ID must be 32 lowercase hexadecimal characters.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id() -> &'static str {
        "0123456789abcdef0123456789abcdef"
    }

    #[test]
    fn cursor_advances_contiguously_and_rejects_gaps() {
        let mut preserved = Preserved::default();
        assert!(preserved.advance_applied_event_cursor(id(), 1).unwrap());
        assert_eq!(preserved.applied_event_sequence(id()).unwrap(), 1);
        assert!(preserved.advance_applied_event_cursor(id(), 2).unwrap());
        assert!(!preserved.advance_applied_event_cursor(id(), 2).unwrap());
        assert!(!preserved.advance_applied_event_cursor(id(), 1).unwrap());
        assert!(preserved.advance_applied_event_cursor(id(), 4).is_err());
        assert_eq!(preserved.applied_event_sequence(id()).unwrap(), 2);
    }

    #[test]
    fn cursor_metadata_round_trips_through_project_extra() {
        let mut preserved = Preserved::default();
        preserved.advance_applied_event_cursor(id(), 1).unwrap();
        let encoded = serde_json::to_value(&preserved.project_extra).unwrap();
        let decoded: Map<String, Value> = serde_json::from_value(encoded).unwrap();
        let reopened = Preserved {
            project_extra: decoded,
            ..Preserved::default()
        };
        assert_eq!(reopened.applied_event_sequence(id()).unwrap(), 1);
    }

    #[test]
    fn merging_newer_live_cursors_never_rolls_back_or_drops_other_metadata() {
        let mut snapshot = Preserved::default();
        snapshot.advance_applied_event_cursor(id(), 1).unwrap();
        snapshot
            .project_extra
            .insert("custom".into(), serde_json::json!({"keep": true}));

        let second_id = "fedcba9876543210fedcba9876543210";
        let mut live = Preserved::default();
        for sequence in 1..=3 {
            live.advance_applied_event_cursor(id(), sequence).unwrap();
        }
        live.advance_applied_event_cursor(second_id, 1).unwrap();

        snapshot.merge_applied_event_cursors_from(&live).unwrap();

        assert_eq!(snapshot.applied_event_sequence(id()).unwrap(), 3);
        assert_eq!(snapshot.applied_event_sequence(second_id).unwrap(), 1);
        assert_eq!(
            snapshot.project_extra.get("custom"),
            Some(&serde_json::json!({"keep": true}))
        );

        let older = Preserved::default();
        snapshot.merge_applied_event_cursors_from(&older).unwrap();
        assert_eq!(snapshot.applied_event_sequence(id()).unwrap(), 3);
    }

    #[test]
    fn invalid_or_duplicate_cursor_metadata_fails_closed() {
        let mut extra = Map::new();
        extra.insert(
            APPLIED_CURSORS_KEY.to_owned(),
            serde_json::json!([
                {"journalId": id(), "sequence": 1},
                {"journalId": id(), "sequence": 2}
            ]),
        );
        assert!(validate_project_extra(&extra).is_err());
    }

    #[test]
    fn journal_id_must_be_canonical_lowercase_hex() {
        let mut preserved = Preserved::default();
        assert!(
            preserved
                .advance_applied_event_cursor("not-an-id", 1)
                .is_err()
        );
        assert!(
            preserved
                .advance_applied_event_cursor("0123456789ABCDEF0123456789ABCDEF", 1)
                .is_err()
        );
    }
}
