//! 音声デバイスの窓口（cpal のホスト）を選ぶ。

/// マイクと再生に使うホスト。
///
/// Linux では ALSA に決める。`PulseAudio` の機能を入れると cpal の既定が替わり、保存したデバイスの ID が
/// 合わなくなるため（`PulseAudio` は「PC の音」だけに使う）。
pub(crate) fn default_host() -> cpal::Host {
    #[cfg(target_os = "linux")]
    if let Ok(host) = cpal::host_from_id(cpal::HostId::Alsa) {
        return host;
    }
    cpal::default_host()
}

/// PC の音（ループバック）を取れる OS か。Linux で音声サーバーが止まっていても `true`
/// （Web会議はマイクだけで始めて知らせ、戻ったら PC の音も録る）。
pub(crate) const LOOPBACK_AVAILABLE: bool = cfg!(any(
    target_os = "linux",
    target_os = "windows",
    target_os = "macos"
));

/// PC の音を取るホスト（取れなければ `None`）。
pub(crate) fn loopback_host() -> Option<cpal::Host> {
    if !LOOPBACK_AVAILABLE {
        return None;
    }
    #[cfg(target_os = "linux")]
    return cpal::host_from_id(cpal::HostId::PulseAudio).ok();
    #[cfg(not(target_os = "linux"))]
    Some(cpal::default_host())
}

/// OS の既定のマイクに従う入力なのに、既定が「PC の音」（出力のモニター）になっているか。
///
/// Linux（`PipeWire`）はマイクが 1 つも無くなると、出力のモニターを既定の入力にして、録音中の入力も
/// つなぎ替える。Web会議では「自分」にも PC の音が入るので、マイクが無いものとして扱う。
#[cfg(target_os = "linux")]
pub(crate) struct DefaultMicrophone(Option<cpal::Host>);

#[cfg(target_os = "linux")]
impl DefaultMicrophone {
    /// `device_id` が OS の既定に従う入力なら見張りを作る（特定の機器なら `None`）。
    pub(crate) fn follow(device_id: Option<&str>) -> Option<Self> {
        let follows = device_id.is_none_or(follows_system_default);
        follows.then_some(Self(None))
    }

    /// マイクが無く、PC の音が代わりになっているか。確かめられなければ `false`。
    pub(crate) fn is_computer_sound(&mut self) -> bool {
        use cpal::traits::{DeviceTrait, HostTrait};
        if self.0.is_none() {
            self.0 = loopback_host();
        }
        let default = self.0.as_ref().and_then(HostTrait::default_input_device);
        let Some(id) = default.and_then(|device| device.id().ok()) else {
            // 音声サーバーが起動し直したかもしれないので、次はつなぎ直す。
            self.0 = None;
            return false;
        };
        id.id().ends_with(".monitor")
    }
}

/// ALSA の入力のうち、OS（`PipeWire`・`PulseAudio`）の既定のマイクに従うもの。
#[cfg(target_os = "linux")]
pub(crate) fn follows_system_default(id: &str) -> bool {
    matches!(
        id,
        "alsa:default" | "alsa:sysdefault" | "alsa:pipewire" | "alsa:pulse"
    )
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn only_inputs_that_follow_the_system_default_are_watched() {
        assert!(DefaultMicrophone::follow(None).is_some());
        assert!(DefaultMicrophone::follow(Some("alsa:pipewire")).is_some());
        assert!(DefaultMicrophone::follow(Some("alsa:hw:CARD=USB,DEV=0")).is_none());
    }
}
