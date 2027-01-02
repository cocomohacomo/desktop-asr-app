//! プロジェクトのメタ情報（`SetProjectMetadata`・`ProjectView.metadata`/`info`）。

use std::time::SystemTime;

use chrono::{DateTime, Local};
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
        recorded_end_at: tidy(view.recorded_end_at.as_ref()),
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

/// 1970-01-01 からの日数（グレゴリオ暦）。
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// `days_from_civil` の逆。
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// `YYYY-MM-DDTHH:MM[:SS]` を `seconds` 秒だけ遅らせる（負なら早める）。ほかの書き方なら無し。
fn delayed(value: &str, seconds: i64) -> Option<String> {
    let (date, time) = value.split_once(['T', ' '])?;
    let numbers = |text: &str, by: char| {
        let parts = text.split(by).map(str::parse::<i64>);
        parts.collect::<Result<Vec<_>, _>>().ok()
    };
    let (date, time) = (numbers(date, '-')?, numbers(time, ':')?);
    let &[year, month, day] = date.as_slice() else {
        return None;
    };
    let (hour, minute, second) = match *time.as_slice() {
        [h, m] => (h, m, 0),
        [h, m, s] => (h, m, s),
        _ => return None,
    };
    let valid = (1..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..24).contains(&hour)
        && (0..60).contains(&minute)
        && (0..60).contains(&second);
    // 2月30日のような、実在しない日も読み取れない書き方とする。
    if !valid || civil_from_days(days_from_civil(year, month, day)) != (year, month, day) {
        return None;
    }
    let total =
        days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second + seconds;
    let (year, month, day) = civil_from_days(total.div_euclid(86_400));
    let clock = total.rem_euclid(86_400);
    let (hour, minute, second) = (clock / 3_600, clock / 60 % 60, clock % 60);
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}"
    ))
}

/// 音声の前を `head` 秒、後ろを `tail` 秒切り取った後のメタ情報。録音の開始・終了時刻をその分だけ動かす
/// （そのままだと、本文の時刻がずれる）。読み取れない書き方なら変えない。
pub(crate) fn trimmed_times(
    metadata: &vdoc::ProjectMetadata,
    (head, tail): (u64, u64),
) -> vdoc::ProjectMetadata {
    let mut metadata = metadata.clone();
    let moved = |value: &mut Option<String>, seconds: u64, sign: i64| {
        let by = i64::try_from(seconds).unwrap_or(0) * sign;
        let new = value.as_deref().and_then(|v| delayed(v, by));
        if by != 0 && new.is_some() {
            *value = new;
        }
    };
    moved(&mut metadata.recorded_at, head, 1);
    moved(&mut metadata.recorded_end_at, tail, -1);
    metadata
}

/// この PC の時刻（`YYYY-MM-DDTHH:MM:SS`）。
pub(crate) fn local_time(at: SystemTime) -> String {
    DateTime::<Local>::from(at)
        .format("%Y-%m-%dT%H:%M:%S")
        .to_string()
}

impl Core {
    /// 録音の開始・終了時刻を入れる（もう入っている時刻は変えない）。
    pub(crate) fn fill_recorded_times(&mut self, start: Option<String>, end: Option<String>) {
        let metadata = &mut self.project.metadata;
        metadata.recorded_at = metadata.recorded_at.take().or(start);
        metadata.recorded_end_at = metadata.recorded_end_at.take().or(end);
        self.mark_changed();
    }

    /// `ProjectView.metadata`。
    pub(crate) fn metadata_view(&self) -> ProjectMetadataView {
        let m = &self.project.metadata;
        ProjectMetadataView {
            title: self.project.meta.title.clone(),
            description: m.description.clone(),
            author: m.author.clone(),
            recorded_at: m.recorded_at.clone(),
            recorded_end_at: m.recorded_end_at.clone(),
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

#[cfg(test)]
mod tests {
    use super::delayed;

    #[test]
    fn 録音開始時刻を遅らせる() {
        let later = |value, seconds| delayed(value, seconds);
        assert_eq!(
            later("2026-12-31T23:59", 61).as_deref(),
            Some("2027-01-01T00:00:01")
        );
        assert_eq!(
            later("2028-02-28 23:59:59", 1).as_deref(),
            Some("2028-02-29T00:00:00")
        );
        assert_eq!(
            later("2026-03-01T00:00:00", 86_400).as_deref(),
            Some("2026-03-02T00:00:00")
        );
        assert_eq!(
            later("2026-03-01T00:00:00", -1).as_deref(),
            Some("2026-02-28T23:59:59")
        );
        assert_eq!(later("2026-02-30T10:00", 5), None);
        assert_eq!(later("12月の会議", 5), None);
        assert_eq!(later("2026-12-01", 5), None);
    }
}
