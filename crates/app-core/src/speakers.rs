//! 話者の作成・改名・統合・削除・役割（UX-05）。
//!
//! 話者一覧の変更は本文の変更と同じ Undo 単位に入れる（`UndoEntry.extra`）。統合は本文の話者 span の
//! 付け替えと一覧からの削除を 1 操作で確定し、どちらかが失敗したら何も変えない。
//! 声紋ストア（アプリ共通・他プロジェクトと共有）には触れない。

use contract::{CommandResult, Id16, RejectCode};
use domain::{SampleRange, SpeakerId, structure};
use editing::{DocumentChange, HeapSize};
use messages::tr;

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
    /// `removed` を一覧の `index` から外し、参照を未割り当てに戻した。`labels` は ASR の話者ラベルの
    /// うち `removed` を指していたもの（削除後は対応を外す。次に出れば新しい話者になる）。
    Deleted {
        removed: SpeakerEntry,
        index: usize,
        labels: Vec<String>,
    },
    RoleChanged {
        id: SpeakerId,
        before: Option<String>,
        after: Option<String>,
    },
    /// 音声の前後の切り取り（残す範囲）。話者ではないが、文書の外の変更として同じ所で戻す。
    Trimmed {
        before: Option<SampleRange>,
        after: Option<SampleRange>,
    },
}

/// Undo の予算に入れる話者操作のヒープ（GPT-MEM-003A）。
impl HeapSize for SpeakerEntry {
    fn heap_bytes(&self) -> usize {
        self.name
            .heap_bytes()
            .saturating_add(self.role.heap_bytes())
    }
}

impl HeapSize for SpeakerOp {
    fn heap_bytes(&self) -> usize {
        match self {
            Self::Created(entry) => entry.heap_bytes(),
            Self::Renamed { before, after, .. } => {
                before.heap_bytes().saturating_add(after.heap_bytes())
            }
            Self::Merged {
                removed, labels, ..
            }
            | Self::Deleted {
                removed, labels, ..
            } => removed.heap_bytes().saturating_add(labels.heap_bytes()),
            Self::RoleChanged { before, after, .. } => {
                before.heap_bytes().saturating_add(after.heap_bytes())
            }
            Self::Trimmed { .. } => 0,
        }
    }
}

fn parse(value: &Id16) -> Option<SpeakerId> {
    SpeakerId::parse(&value.0)
}

/// 話者名の全角の数字を半角にする（日本語入力のまま番号を打っても、自動の「話者1」とそろえる）。
pub(crate) fn half_width_digits(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '０'..='９' => char::from(b'0' + u8::try_from(c as u32 - '０' as u32).unwrap_or(0)),
            _ => c,
        })
        .collect()
}

/// 使われている話者名か。数字の全角・半角は区別しない。
fn same_name(a: &str, b: &str) -> bool {
    a == b || half_width_digits(a) == half_width_digits(b)
}

/// 自動で付ける「話者{number}」が、すでにあるか（「話者 １」のような書き方も同じとみなす）。
pub(crate) fn number_taken(speakers: &[SpeakerEntry], number: usize) -> bool {
    let name = tr!("appSpeakers.numberTaken", number = number);
    speakers.iter().any(|s| {
        let compact: String = s.name.chars().filter(|c| !c.is_whitespace()).collect();
        half_width_digits(&compact) == name
    })
}

impl Core {
    fn speaker_name(&self, raw: &str, except: Option<SpeakerId>) -> Result<String, CommandResult> {
        let name = raw.trim();
        if name.is_empty() {
            return Err(CommandResult::rejected(
                RejectCode::InvalidSetting,
                tr!("appSpeakers.speakerName"),
            ));
        }
        if name.chars().count() > MAX_NAME_CHARS {
            return Err(CommandResult::rejected(
                RejectCode::InvalidSetting,
                tr!("appSpeakers.speakerName2", max_name_chars = MAX_NAME_CHARS),
            ));
        }
        if self
            .speakers
            .iter()
            .any(|s| Some(s.id) != except && same_name(&s.name, name))
        {
            return Err(CommandResult::rejected(
                RejectCode::InvalidSetting,
                tr!("appSpeakers.speakerName3"),
            ));
        }
        // 今の名前のままなら書き換えない。
        if self.speakers.iter().any(|s| s.name == name) {
            return Ok(name.to_owned());
        }
        Ok(half_width_digits(name))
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
        let op = SpeakerOp::Created(SpeakerEntry {
            id,
            name,
            role: None,
        });
        self.record_speaker_ops(tr!("appSpeakers.createSpeaker"), op)
    }

    pub(crate) fn rename_speaker(&mut self, speaker: &Id16, name: &str) -> Outcome {
        if let Some(rejection) = self.saving_rejection() {
            return (rejection, Vec::new());
        }
        let Some(entry) = parse(speaker).and_then(|id| self.speakers.iter().find(|s| s.id == id))
        else {
            return reject(RejectCode::UnknownItem, tr!("appSpeakers.renameSpeaker"));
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
        self.record_speaker_ops(tr!("appSpeakers.renameSpeaker2"), op)
    }

    pub(crate) fn merge_speakers(&mut self, base: u64, source: &Id16, target: &Id16) -> Outcome {
        let (Some(source), Some(target)) = (parse(source), parse(target)) else {
            return reject(RejectCode::UnknownItem, tr!("appSpeakers.renameSpeaker"));
        };
        if source == target {
            return reject(RejectCode::InvalidSetting, tr!("appSpeakers.mergeSpeakers"));
        }
        let Some(index) = self.speakers.iter().position(|s| s.id == source) else {
            return reject(RejectCode::UnknownItem, tr!("appSpeakers.mergeSpeakers2"));
        };
        if !self.speakers.iter().any(|s| s.id == target) {
            return reject(RejectCode::UnknownItem, tr!("appSpeakers.mergeSpeakers3"));
        }
        let removed = self.speakers[index].clone();
        let labels = self.labels_of(source);
        let op = SpeakerOp::Merged {
            removed,
            index,
            target,
            labels,
        };
        self.edit_with_speakers(base, tr!("appSpeakers.mergeSpeakers4"), vec![op], |doc| {
            structure::replace_speaker(doc, source, Some(target))
        })
    }

    pub(crate) fn delete_speaker(&mut self, base: u64, speaker: &Id16) -> Outcome {
        let Some(id) = parse(speaker) else {
            return reject(RejectCode::UnknownItem, tr!("appSpeakers.renameSpeaker"));
        };
        let Some(index) = self.speakers.iter().position(|s| s.id == id) else {
            return reject(RejectCode::UnknownItem, tr!("appSpeakers.renameSpeaker"));
        };
        let removed = self.speakers[index].clone();
        let labels = self.labels_of(id);
        let op = SpeakerOp::Deleted {
            removed,
            index,
            labels,
        };
        self.edit_with_speakers(base, tr!("appSpeakers.deleteSpeaker"), vec![op], |doc| {
            structure::replace_speaker(doc, id, None)
        })
    }

    pub(crate) fn set_speaker_role(&mut self, speaker: &Id16, role: Option<&str>) -> Outcome {
        if let Some(rejection) = self.saving_rejection() {
            return (rejection, Vec::new());
        }
        let Some(entry) = parse(speaker).and_then(|id| self.speakers.iter().find(|s| s.id == id))
        else {
            return reject(RejectCode::UnknownItem, tr!("appSpeakers.renameSpeaker"));
        };
        let after = role.map(str::trim).filter(|r| !r.is_empty());
        if after.is_some_and(|r| r.chars().count() > MAX_NAME_CHARS) {
            return reject(
                RejectCode::InvalidSetting,
                tr!(
                    "appSpeakers.setSpeakerRole",
                    max_name_chars = MAX_NAME_CHARS
                ),
            );
        }
        let after = after.map(str::to_owned);
        if after == entry.role {
            return (CommandResult::Accepted, Vec::new());
        }
        let op = SpeakerOp::RoleChanged {
            id: entry.id,
            before: entry.role.clone(),
            after,
        };
        self.record_speaker_ops(tr!("appSpeakers.setSpeakerRole2"), op)
    }

    pub(crate) fn labels_of(&self, id: SpeakerId) -> Vec<String> {
        self.recognition
            .speakers
            .iter()
            .filter(|(_, s)| *s == id)
            .map(|(label, _)| label.clone())
            .collect()
    }

    /// 話者一覧の変更を前向きに当てる（記録・Redo）。
    pub(crate) fn apply_speaker_ops(&mut self, ops: &[SpeakerOp]) {
        for op in ops {
            match op {
                SpeakerOp::Trimmed { after, .. } => self.trim = *after,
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
                SpeakerOp::Deleted {
                    removed, labels, ..
                } => {
                    self.speakers.retain(|s| s.id != removed.id);
                    self.recognition
                        .speakers
                        .retain(|(label, _)| !labels.contains(label));
                }
                SpeakerOp::RoleChanged { id, after, .. } => {
                    if let Some(s) = self.speakers.iter_mut().find(|s| s.id == *id) {
                        s.role.clone_from(after);
                    }
                }
            }
        }
    }

    /// 話者一覧の変更を戻す（Undo）。後ろから順に戻す。
    pub(crate) fn revert_speaker_ops(&mut self, ops: &[SpeakerOp]) {
        for op in ops.iter().rev() {
            match op {
                SpeakerOp::Trimmed { before, .. } => self.trim = *before,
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
                SpeakerOp::Deleted {
                    removed,
                    index,
                    labels,
                } => {
                    if !self.speakers.iter().any(|s| s.id == removed.id) {
                        let at = (*index).min(self.speakers.len());
                        self.speakers.insert(at, removed.clone());
                    }
                    for label in labels {
                        self.recognition.speakers.push((label.clone(), removed.id));
                    }
                }
                SpeakerOp::RoleChanged { id, before, .. } => {
                    if let Some(s) = self.speakers.iter_mut().find(|s| s.id == *id) {
                        s.role.clone_from(before);
                    }
                }
            }
        }
    }

    /// 本文の変更が無い話者の操作を記録して確定する。
    pub(crate) fn record_speaker_ops(&mut self, label: &str, op: SpeakerOp) -> Outcome {
        self.with_history_op(|core| {
            core.advance_content_epoch();
            let ops = vec![op];
            core.apply_speaker_ops(&ops);
            core.history
                .record_with(label, DocumentChange::default(), ops);
            let document = core.document().clone();
            (CommandResult::Accepted, core.commit(document))
        })
    }
}
