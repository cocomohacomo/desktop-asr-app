//! 録音の入力デバイスの一覧と選択（UX-06）。
//!
//! 一覧は OS から取り直すたびに作る（抜き差しで変わる）。選んだデバイスの ID はアプリ共通の設定として
//! 保存し、次の録音の開始から使う。選んだデバイスが無ければ録音の開始が失敗する（黙って既定に
//! 切り替えない）。

use audio::InputDevice;
use contract::{CommandResult, CoreEvent, InputDeviceView, InputDevicesView, RejectCode};

use crate::core::{Core, Outcome, reject};

pub(crate) const INPUT_DEVICE: &str = "audio.inputDevice";

/// OS から取った一覧（取れなければ理由）。
pub(crate) type DeviceList = Result<Vec<InputDevice>, String>;

impl Core {
    /// 録音に使う入力デバイス（無しは OS の既定）。
    pub fn input_device(&self) -> Option<&str> {
        self.settings.input_device.as_deref()
    }

    pub(crate) fn input_devices_event(&self, list: &DeviceList) -> CoreEvent {
        let selected = self.settings.input_device.clone();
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
                    })
                    .collect::<Vec<_>>(),
                None,
            ),
            Err(message) => (Vec::new(), Some(message.clone())),
        };
        let selected_missing = error.is_none()
            && selected
                .as_ref()
                .is_some_and(|id| !devices.iter().any(|d| &d.id == id));
        CoreEvent::InputDevicesChanged {
            devices: InputDevicesView {
                devices,
                selected,
                selected_missing,
                error,
            },
        }
    }

    /// 入力デバイスを選ぶ。今の一覧に無い ID は拒否する（既定に戻すのはいつでもできる）。
    pub(crate) fn set_input_device(&mut self, id: Option<&str>, list: &DeviceList) -> Outcome {
        let id = id.map(str::trim).filter(|id| !id.is_empty());
        if let Some(id) = id {
            match list {
                Ok(devices) if devices.iter().any(|d| d.id == id) => {}
                Ok(_) => {
                    return reject(
                        RejectCode::UnknownItem,
                        "選んだ入力デバイスが見つかりません。一覧を更新してください。",
                    );
                }
                Err(message) => {
                    return reject(
                        RejectCode::FeatureUnavailable,
                        format!("入力デバイスを確かめられません: {message}"),
                    );
                }
            }
        }
        let next = id.map(str::to_owned);
        let mut events = Vec::new();
        if self.settings.input_device != next {
            self.settings.input_device.clone_from(&next);
            events.extend(self.persist_setting(INPUT_DEVICE, &next.unwrap_or_default()));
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
}
