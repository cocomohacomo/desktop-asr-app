//! プロジェクトのメタ情報（`SetProjectMetadata`・`ProjectView.metadata`/`info`）。

use contract::{
    CommandResult, CoreEvent, MetadataFieldView, ProjectInfoView, ProjectMetadataView, RejectCode,
};

use crate::core::{Core, Outcome, reject};

/// 前後の空白を除き、空なら無しにする。
fn tidy(value: Option<&String>) -> Option<String> {
    value
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

/// 前後の空白を除き、空の要素を捨てる。
fn tidy_list(items: &[String]) -> Vec<String> {
    items
        .iter()
        .map(|item| item.trim().to_owned())
        .filter(|item| !item.is_empty())
        .collect()
}

/// 画面の入力を .vdoc の形にする（題名は別）。保存されている知らない項目は残す。
fn to_metadata(
    view: &ProjectMetadataView,
    extra: serde_json::Map<String, serde_json::Value>,
) -> vdoc::ProjectMetadata {
    vdoc::ProjectMetadata {
        description: view
            .description
            .as_deref()
            .map(|d| d.trim_end().trim_start_matches(['\n', '\r']))
            .filter(|d| !d.trim().is_empty())
            .map(|d| d.replace("\r\n", "\n")),
        author: tidy(view.author.as_ref()),
        recorded_at: tidy(view.recorded_at.as_ref()),
        location: tidy(view.location.as_ref()),
        participants: tidy_list(&view.participants),
        tags: tidy_list(&view.tags),
        custom: view
            .custom
            .iter()
            .filter(|f| !(f.key.trim().is_empty() && f.value.trim().is_empty()))
            .map(|f| vdoc::MetadataField {
                key: f.key.trim().to_owned(),
                value: f.value.trim_end().replace("\r\n", "\n"),
            })
            .collect(),
        extra,
    }
}

impl Core {
    /// `ProjectView.metadata`。
    pub(crate) fn metadata_view(&self) -> ProjectMetadataView {
        let m = &self.project.metadata;
        ProjectMetadataView {
            title: self.project.meta.title.clone(),
            description: m.description.clone(),
            author: m.author.clone(),
            recorded_at: m.recorded_at.clone(),
            location: m.location.clone(),
            participants: m.participants.clone(),
            tags: m.tags.clone(),
            custom: m
                .custom
                .iter()
                .map(|f| MetadataFieldView {
                    key: f.key.clone(),
                    value: f.value.clone(),
                })
                .collect(),
        }
    }

    /// `ProjectView.info`。
    pub(crate) fn info_view(&self) -> ProjectInfoView {
        let meta = &self.project.meta;
        ProjectInfoView {
            project_id: meta.project_id.to_string(),
            created_at: meta.created_at.clone(),
            created_by: format!("{} {}", meta.created_by.app, meta.created_by.version),
            updated_at: self.project.updated_at().map(str::to_owned),
        }
    }

    /// `SetProjectMetadata`。同じ内容なら何もしない。
    pub(crate) fn set_project_metadata(&mut self, view: &ProjectMetadataView) -> Outcome {
        let title = tidy(view.title.as_ref());
        let metadata = to_metadata(view, self.project.metadata.extra.clone());
        if let Err(message) =
            vdoc::check_title(title.as_deref()).and_then(|()| vdoc::check_metadata(&metadata))
        {
            return reject(RejectCode::InvalidSetting, message);
        }
        if self.project.meta.title == title && self.project.metadata == metadata {
            return (CommandResult::Accepted, Vec::new());
        }
        self.project.meta.title = title;
        self.project.metadata = metadata;
        self.mark_changed();
        let events: Vec<CoreEvent> = vec![self.project_event()];
        (CommandResult::Accepted, events)
    }
}
