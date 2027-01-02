//! 録音の入力デバイスの一覧と選択（UX-06）。
//!
//! 一覧は OS から取り直すたびに作る（抜き差しで変わる）。選んだデバイスの ID はアプリ共通の設定として
//! 保存し、次の録音の開始から使う。選んだデバイスが無ければ録音の開始が失敗する（黙って既定に
//! 切り替えない）。

use audio::InputDevice;
use contract::{CommandResult, CoreEvent, InputDeviceView, InputDevicesView, RejectCode};
use messages::tr;

use crate::core::{Core, Outcome, reject};

pub(crate) const INPUT_DEVICE: &str = "audio.inputDevice";
pub(crate) const INPUT_CHANNELS: &str = "audio.inputChannels";

/// OS から取った一覧（取れなければ理由）。
pub(crate) type DeviceList = Result<Vec<InputDevice>, String>;

impl Core {
    /// 録音に使う入力デバイス（無しは OS の既定のマイク）。選んでいなければ、録れる環境では Web会議。
    pub fn input_device(&self) -> Option<&str> {
        self.settings.input_device.as_deref().or(self
            .settings
            .meeting_supported
            .then_some(audio::MEETING_DEFAULT))
    }

    /// 録音に使うのが Web会議（マイクと PC の音の両方）か。
    pub(crate) fn input_is_meeting(&self) -> bool {
        self.input_device()
            .is_some_and(|id| audio::meeting_targets(id).is_some())
    }

    /// 選んだ ID のデバイスが一覧にあるか（Web会議は、選んだマイクと出力の両方）。
    fn input_exists(id: &str, devices: &[InputDevice]) -> bool {
        let listed = |id: &str| devices.iter().any(|d| d.id == id);
        match audio::meeting_targets(id) {
            Some((mic, output)) => {
                mic.is_none_or(listed)
                    && output.is_none_or(|id| listed(&format!("{}{id}", audio::LOOPBACK_PREFIX)))
            }
            None => id == audio::MIC_DEFAULT || listed(id),
        }
    }

    /// 録音に使う入力チャンネル（無しはすべて）。Web会議は常に両方。
    pub fn input_channels(&self) -> Option<&[u16]> {
        self.settings
            .input_channels
            .as_deref()
            .filter(|_| !self.input_is_meeting())
    }

    /// 入力レベルの確認中かを覚える（一覧の表示に出す）。
    pub(crate) fn set_input_level_test(&mut self, active: bool, list: &DeviceList) -> CoreEvent {
        self.settings.input_level_test = active;
        self.input_devices_event(list)
    }

    /// 使う入力チャンネルを選ぶ。選んだデバイス（無しは既定）のチャンネル数を超える番号は拒否する。
    pub(crate) fn set_input_channels(
        &mut self,
        channels: Option<&[u16]>,
        list: &DeviceList,
    ) -> Outcome {
        let mut next: Option<Vec<u16>> = None;
        if let Some(channels) = channels {
            let mut picked: Vec<u16> = Vec::new();
            for &c in channels {
                if !picked.contains(&c) {
                    picked.push(c);
                }
            }
            if picked.is_empty() {
                return reject(
                    RejectCode::InvalidSetting,
                    tr!("appInputDevice.setInputChannels"),
                );
            }
            if self.input_is_meeting() {
                return reject(
                    RejectCode::InvalidSetting,
                    tr!("appInputDevice.setInputChannels2"),
                );
            }
            let available = list.as_ref().ok().and_then(|devices| {
                devices
                    .iter()
                    .find(|d| match self.input_device() {
                        Some(id) if id != audio::MIC_DEFAULT => d.id == id,
                        _ => d.is_default,
                    })
                    .and_then(|d| d.channels)
            });
            if let Some(available) = available
                && let Some(&over) = picked.iter().find(|&&c| c >= available)
            {
                return reject(
                    RejectCode::InvalidSetting,
                    tr!(
                        "appInputDevice.setInputChannels3",
                        over = u32::from(over) + 1,
                        available = available
                    ),
                );
            }
            next = Some(picked);
        }
        let mut events = Vec::new();
        if self.settings.input_channels != next {
            self.settings.input_channels.clone_from(&next);
            events.extend(self.persist_setting(INPUT_CHANNELS, &next.unwrap_or_default()));
        }
        events.push(self.input_devices_event(list));
        (CommandResult::Accepted, events)
    }

    pub(crate) fn input_devices_event(&self, list: &DeviceList) -> CoreEvent {
        let selected = self.settings.input_device.clone();
        let selected_missing = match (&selected, list) {
            (Some(id), Ok(devices)) => !Self::input_exists(id, devices),
            _ => false,
        };
        let (devices, error) = match list {
            Ok(devices) => (
                devices
                    .iter()
                    .map(|d| InputDeviceView {
                        id: d.id.clone(),
                        name: d.name.clone(),
                        is_default: d.is_default,
                        channels: d.channels,
                        sample_rate: d.sample_rate,
                        loopback: d.loopback,
                    })
                    .collect::<Vec<_>>(),
                None,
            ),
            Err(message) => (Vec::new(), Some(message.clone())),
        };
        CoreEvent::InputDevicesChanged {
            devices: InputDevicesView {
                devices,
                selected,
                selected_missing,
                error,
                selected_channels: self.input_channels().map(<[u16]>::to_vec),
                level_test: self.settings.input_level_test,
                loopback_supported: self.settings.meeting_supported,
            },
        }
    }

    /// 入力デバイスを選ぶ。今の一覧に無い ID は拒否する（標準に戻すのはいつでもできる）。
    pub(crate) fn set_input_device(&mut self, id: Option<&str>, list: &DeviceList) -> Outcome {
        let id = id.map(str::trim).filter(|id| !id.is_empty());
        if let Some(id) = id {
            match list {
                Ok(_)
                    if audio::meeting_targets(id).is_some() && !self.settings.meeting_supported =>
                {
                    return reject(
                        RejectCode::FeatureUnavailable,
                        tr!("appInputDevice.setInputDevice"),
                    );
                }
                Ok(devices) if Self::input_exists(id, devices) => {}
                Ok(_) => {
                    return reject(
                        RejectCode::UnknownItem,
                        tr!("appInputDevice.setInputDevice2"),
                    );
                }
                Err(message) => {
                    return reject(
                        RejectCode::FeatureUnavailable,
                        tr!("appInputDevice.setInputDevice3", message = message),
                    );
                }
            }
        }
        let next = id.map(str::to_owned);
        let mut events = Vec::new();
        if self.settings.input_device != next {
            self.settings.input_device.clone_from(&next);
            events.extend(self.persist_setting(INPUT_DEVICE, &next.unwrap_or_default()));
            // チャンネルの番号はデバイスごとなので、すべてに戻す。
            if self.settings.input_channels.take().is_some() {
                events.extend(self.persist_setting(INPUT_CHANNELS, &Vec::<u16>::new()));
            }
        }
        events.push(self.input_devices_event(list));
        (CommandResult::Accepted, events)
    }
}

#[cfg(test)]
mod tests {
    use contract::{CommandResult, CoreEvent, RejectCode};
    use domain::testing::SequentialIdSource;
    use domain::{SampleRate, TranscriptDocument};

    use super::*;

    fn core() -> Core {
        Core::new(
            TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(SequentialIdSource::default()),
        )
    }

    fn device(id: &str, is_default: bool) -> InputDevice {
        InputDevice {
            id: id.into(),
            name: format!("マイク {id}"),
            is_default,
            channels: Some(2),
            sample_rate: Some(48_000),
            loopback: false,
        }
    }

    fn view(events: &[CoreEvent]) -> &InputDevicesView {
        events
            .iter()
            .find_map(|e| match e {
                CoreEvent::InputDevicesChanged { devices } => Some(devices),
                _ => None,
            })
            .expect("一覧が届く")
    }

    #[test]
    fn select_known_device_and_report_when_it_disappears() {
        let mut core = core();
        let list: DeviceList = Ok(vec![device("a", true), device("b", false)]);
        let (result, events) = core.set_input_device(Some("b"), &list);
        assert_eq!(result, CommandResult::Accepted);
        assert_eq!(core.input_device(), Some("b"));
        let shown = view(&events);
        assert_eq!(shown.selected.as_deref(), Some("b"));
        assert!(!shown.selected_missing);
        assert_eq!(shown.devices[1].channels, Some(2));

        // 抜いた後の一覧では、選んだデバイスが無いと示す（黙って既定に変えない）。
        let unplugged: DeviceList = Ok(vec![device("a", true)]);
        let CoreEvent::InputDevicesChanged { devices } = core.input_devices_event(&unplugged)
        else {
            panic!("一覧")
        };
        assert!(devices.selected_missing);
        assert_eq!(core.input_device(), Some("b"));

        // 既定に戻すのは一覧に関わらずできる。
        let (result, _) = core.set_input_device(None, &unplugged);
        assert_eq!(result, CommandResult::Accepted);
        assert_eq!(core.input_device(), None);
    }

    /// 選んでいなければ、録れる環境では Web会議。マイクへは `mic:default` で切り替えられる。
    #[test]
    fn meeting_is_the_default_where_it_can_be_recorded() {
        let mut core = core();
        let mut output = device("loopback:out", false);
        output.loopback = true;
        let list: DeviceList = Ok(vec![device("a", true), output]);
        assert_eq!(core.input_device(), None);
        assert!(!core.input_is_meeting());
        assert!(matches!(
            core.set_input_device(Some("meeting:a|out"), &list).0,
            CommandResult::Rejected {
                code: RejectCode::FeatureUnavailable,
                ..
            }
        ));

        core.settings.meeting_supported = true;
        assert_eq!(core.input_device(), Some(audio::MEETING_DEFAULT));
        assert!(core.recognizes_recording_as_meeting());
        assert!(matches!(
            core.set_input_channels(Some(&[0]), &list).0,
            CommandResult::Rejected { .. }
        ));

        for id in [audio::MIC_DEFAULT, "a", "loopback:out"] {
            let (result, events) = core.set_input_device(Some(id), &list);
            assert_eq!(result, CommandResult::Accepted);
            assert!(!view(&events).selected_missing);
            assert!(!core.input_is_meeting());
            assert!(!core.recognizes_recording_as_meeting());
        }
        let (result, _) = core.set_input_device(Some("meeting:a|out"), &list);
        assert_eq!(result, CommandResult::Accepted);
        assert!(core.input_is_meeting());
        let (result, _) = core.set_input_device(Some("meeting:a|gone"), &list);
        assert!(matches!(result, CommandResult::Rejected { .. }));
        // 選んだ片方が外れたら、無いと示す。
        let CoreEvent::InputDevicesChanged { devices } =
            core.input_devices_event(&Ok(vec![device("a", true)]))
        else {
            panic!("一覧")
        };
        assert!(devices.selected_missing);
        core.set_input_device(None, &list);
        assert_eq!(core.input_device(), Some(audio::MEETING_DEFAULT));
    }

    #[test]
    fn unknown_device_or_failed_listing_is_rejected() {
        let mut core = core();
        let list: DeviceList = Ok(vec![device("a", true)]);
        let (result, events) = core.set_input_device(Some("zz"), &list);
        assert!(matches!(
            result,
            CommandResult::Rejected {
                code: RejectCode::UnknownItem,
                ..
            }
        ));
        assert_eq!(events.len(), 0);
        let failed: DeviceList = Err("列挙できません".into());
        let (result, _) = core.set_input_device(Some("a"), &failed);
        assert!(matches!(
            result,
            CommandResult::Rejected {
                code: RejectCode::FeatureUnavailable,
                ..
            }
        ));
        assert_eq!(core.input_device(), None);
        let CoreEvent::InputDevicesChanged { devices } = core.input_devices_event(&failed) else {
            panic!("一覧")
        };
        assert_eq!(devices.error.as_deref(), Some("列挙できません"));
        assert!(!devices.selected_missing);
    }

    #[test]
    fn チャンネルはデバイスの数まで選べ_デバイスを変えるとすべてに戻る() {
        let mut core = core();
        let list: DeviceList = Ok(vec![device("a", true), device("b", false)]);
        let (result, events) = core.set_input_channels(Some(&[1, 0, 1]), &list);
        assert_eq!(result, CommandResult::Accepted);
        assert_eq!(view(&events).selected_channels, Some(vec![1, 0]));
        let (result, _) = core.set_input_channels(Some(&[2]), &list);
        assert!(matches!(
            result,
            CommandResult::Rejected {
                code: RejectCode::InvalidSetting,
                ..
            }
        ));
        assert_eq!(core.input_channels(), Some(&[1, 0][..]));
        let (_, events) = core.set_input_device(Some("b"), &list);
        assert_eq!(view(&events).selected_channels, None);
        assert_eq!(core.input_channels(), None);
    }
}
