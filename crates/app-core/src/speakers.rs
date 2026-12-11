//! 話者の作成・改名・統合（UX-05）。
//!
//! 話者一覧の変更は本文の変更と同じ Undo 単位に入れる（`UndoEntry.extra`）。統合は本文の話者 span の
//! 付け替えと一覧からの削除を 1 操作で確定し、どちらかが失敗したら何も変えない。
//! 声紋ストア（アプリ共通・他プロジェクトと共有）には触れない。

use contract::{CommandResult, Id16, RejectCode};
use domain::{SpeakerId, structure};
use editing::DocumentChange;

use crate::core::{Core, Outcome, SpeakerEntry, reject};

/// 表示名の長さの上限（書記素ではなく文字数で十分）。
const MAX_NAME_CHARS: usize = 64;

/// Undo 単位に含まれる話者一覧の変更。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SpeakerOp {
    Created(SpeakerEntry),
    Renamed {
        id: SpeakerId,
        before: String,
        after: String,
    },
    /// `removed` を一覧の `index` から外し、参照を `target` に付け替えた。
    /// `labels` は ASR の話者ラベルのうち `removed` を指していたもの（統合後は `target` を指す）。
    Merged {
        removed: SpeakerEntry,
        index: usize,
        target: SpeakerId,
        labels: Vec<String>,
    },
}

fn parse(value: &Id16) -> Option<SpeakerId> {
    SpeakerId::parse(&value.0)
}

impl Core {
    fn speaker_name(&self, raw: &str, except: Option<SpeakerId>) -> Result<String, CommandResult> {
        let name = raw.trim();
        if name.is_empty() {
            return Err(CommandResult::rejected(
                RejectCode::InvalidSetting,
                "話者名を入力してください。",
            ));
        }
        if name.chars().count() > MAX_NAME_CHARS {
            return Err(CommandResult::rejected(
                RejectCode::InvalidSetting,
                format!("話者名は {MAX_NAME_CHARS} 文字までです。"),
            ));
        }
        if self
            .speakers
            .iter()
            .any(|s| Some(s.id) != except && s.name == name)
        {
            return Err(CommandResult::rejected(
                RejectCode::InvalidSetting,
                "同じ名前の話者がいます。別の名前にしてください。",
            ));
        }
        Ok(name.to_owned())
    }

    pub(crate) fn create_speaker(&mut self, name: &str) -> Outcome {
        if let Some(rejection) = self.saving_rejection() {
            return (rejection, Vec::new());
        }
        let name = match self.speaker_name(name, None) {
            Ok(name) => name,
            Err(rejected) => return (rejected, Vec::new()),
        };
        let taken: Vec<SpeakerId> = self.speakers.iter().map(|s| s.id).collect();
        let id = SpeakerId(self.ids.new_id(&|id| taken.iter().any(|t| t.0 == id)));
        let op = SpeakerOp::Created(SpeakerEntry { id, name });
        self.record_speaker_ops("話者の作成", op)
    }

    pub(crate) fn rename_speaker(&mut self, speaker: &Id16, name: &str) -> Outcome {
        if let Some(rejection) = self.saving_rejection() {
            return (rejection, Vec::new());
        }
        let Some(entry) = parse(speaker).and_then(|id| self.speakers.iter().find(|s| s.id == id))
        else {
            return reject(RejectCode::UnknownItem, "話者が見つかりません。");
        };
        let id = entry.id;
        let before = entry.name.clone();
        let after = match self.speaker_name(name, Some(id)) {
            Ok(name) => name,
            Err(rejected) => return (rejected, Vec::new()),
        };
        if after == before {
            return (CommandResult::Accepted, Vec::new());
        }
        let op = SpeakerOp::Renamed { id, before, after };
        self.record_speaker_ops("話者名の変更", op)
    }

    pub(crate) fn merge_speakers(&mut self, base: u64, source: &Id16, target: &Id16) -> Outcome {
        let (Some(source), Some(target)) = (parse(source), parse(target)) else {
            return reject(RejectCode::UnknownItem, "話者が見つかりません。");
        };
        if source == target {
            return reject(
                RejectCode::InvalidSetting,
                "同じ話者どうしは統合できません。",
            );
        }
        let Some(index) = self.speakers.iter().position(|s| s.id == source) else {
            return reject(RejectCode::UnknownItem, "統合元の話者が見つかりません。");
        };
        if !self.speakers.iter().any(|s| s.id == target) {
            return reject(RejectCode::UnknownItem, "統合先の話者が見つかりません。");
        }
        let removed = self.speakers[index].clone();
        let labels = self
            .recognition
            .speakers
            .iter()
            .filter(|(_, id)| *id == source)
            .map(|(label, _)| label.clone())
            .collect();
        let op = SpeakerOp::Merged {
            removed,
            index,
            target,
            labels,
        };
        self.edit_with_speakers(base, "話者の統合", vec![op], |doc| {
            structure::replace_speaker(doc, source, Some(target))
        })
    }

    /// 話者一覧の変更を前向きに当てる（記録・Redo）。
    pub(crate) fn apply_speaker_ops(&mut self, ops: &[SpeakerOp]) {
        for op in ops {
            match op {
                SpeakerOp::Created(entry) => self.speakers.push(entry.clone()),
                SpeakerOp::Renamed { id, after, .. } => {
                    if let Some(s) = self.speakers.iter_mut().find(|s| s.id == *id) {
                        s.name.clone_from(after);
                    }
                }
                SpeakerOp::Merged {
                    removed,
                    target,
                    labels,
                    ..
                } => {
                    self.speakers.retain(|s| s.id != removed.id);
                    for (label, id) in &mut self.recognition.speakers {
                        if labels.contains(label) {
                            *id = *target;
                        }
                    }
                }
            }
        }
    }

    /// 話者一覧の変更を戻す（Undo）。後ろから順に戻す。
    pub(crate) fn revert_speaker_ops(&mut self, ops: &[SpeakerOp]) {
        for op in ops.iter().rev() {
            match op {
                SpeakerOp::Created(entry) => self.speakers.retain(|s| s.id != entry.id),
                SpeakerOp::Renamed { id, before, .. } => {
                    if let Some(s) = self.speakers.iter_mut().find(|s| s.id == *id) {
                        s.name.clone_from(before);
                    }
                }
                SpeakerOp::Merged {
                    removed,
                    index,
                    labels,
                    ..
                } => {
                    if !self.speakers.iter().any(|s| s.id == removed.id) {
                        let at = (*index).min(self.speakers.len());
                        self.speakers.insert(at, removed.clone());
                    }
                    for (label, id) in &mut self.recognition.speakers {
                        if labels.contains(label) {
                            *id = removed.id;
                        }
                    }
                }
            }
        }
    }

    /// 本文の変更が無い話者の操作を記録して確定する。
    fn record_speaker_ops(&mut self, label: &str, op: SpeakerOp) -> Outcome {
        let ops = vec![op];
        self.apply_speaker_ops(&ops);
        self.history
            .record_with(label, DocumentChange::default(), ops);
        let document = self.document().clone();
        (CommandResult::Accepted, self.commit(document))
    }
}
