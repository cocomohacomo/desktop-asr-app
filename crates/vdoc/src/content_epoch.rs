//! Durable semantic content epochs for restart-time ASR recovery.
//!
//! An epoch identifies a transcript mutation lineage, not a save revision. It is
//! intentionally independent of the bounded revision history: checkpoint saves
//! preserve the epoch, while user edits and replacement operations must rotate it.

use domain::Id16;
use serde_json::Value;

use crate::error::{VdocError, VdocErrorKind, VdocResult};
use crate::read::Preserved;

const KEY: &str = "asrContentEpoch";

impl Preserved {
    /// Read the content epoch. Missing metadata is a legacy/unbound state and is
    /// never inferred from a Revision ID.
    pub fn content_epoch(&self) -> VdocResult<Option<Id16>> {
        let Some(value) = self.project_extra.get(KEY) else {
            return Ok(None);
        };
        let Some(value) = value.as_str() else {
            return Err(VdocError::new(
                VdocErrorKind::Schema,
                "ASR content epoch metadata must be a string.",
            ));
        };
        Id16::parse(value).map(Some).ok_or_else(|| {
            VdocError::new(
                VdocErrorKind::Schema,
                "ASR content epoch metadata is not a valid 128-bit ID.",
            )
        })
    }

    /// Persist a new semantic content epoch in project metadata. The caller must
    /// include this Preserved value in the same atomic snapshot as the document.
    pub fn set_content_epoch(&mut self, epoch: Id16) {
        self.project_extra
            .insert(KEY.to_owned(), Value::String(epoch.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_epoch_is_legacy_and_never_inferred() {
        assert_eq!(Preserved::default().content_epoch().unwrap(), None);
    }

    #[test]
    fn epoch_round_trips_and_rejects_malformed_metadata() {
        let epoch = Id16::parse("0123456789abcdef").unwrap();
        let mut preserved = Preserved::default();
        preserved.set_content_epoch(epoch);
        assert_eq!(preserved.content_epoch().unwrap(), Some(epoch));

        preserved
            .project_extra
            .insert(KEY.to_owned(), Value::String("not-an-id".into()));
        assert!(preserved.content_epoch().is_err());
    }

    #[test]
    fn unrelated_project_metadata_is_preserved() {
        let mut preserved = Preserved::default();
        preserved.project_extra.insert(
            "custom".into(),
            serde_json::json!({"keep": true}),
        );
        preserved.set_content_epoch(Id16::parse("0123456789abcdef").unwrap());
        assert_eq!(
            preserved.project_extra.get("custom"),
            Some(&serde_json::json!({"keep": true}))
        );
    }
}
