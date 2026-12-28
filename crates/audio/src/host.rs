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

/// PC の音（ループバック）を取れるか。
pub(crate) fn loopback_available() -> bool {
    #[cfg(target_os = "linux")]
    return cpal::available_hosts().contains(&cpal::HostId::PulseAudio);
    #[cfg(not(target_os = "linux"))]
    cfg!(any(target_os = "windows", target_os = "macos"))
}

/// PC の音を取るホスト（取れなければ `None`）。
pub(crate) fn loopback_host() -> Option<cpal::Host> {
    if !loopback_available() {
        return None;
    }
    #[cfg(target_os = "linux")]
    return cpal::host_from_id(cpal::HostId::PulseAudio).ok();
    #[cfg(not(target_os = "linux"))]
    Some(cpal::default_host())
}

/// 出力デバイスの音を取る入力。Windows・macOS は出力デバイスをそのまま入力として開ける。
/// `PulseAudio` は出力ごとにある「モニター」という入力を開く。
#[cfg_attr(not(target_os = "linux"), allow(clippy::unnecessary_wraps))] // Linux では見つからないことがある
pub(crate) fn loopback_input(host: &cpal::Host, output: &cpal::Device) -> Option<cpal::Device> {
    #[cfg(target_os = "linux")]
    {
        use cpal::traits::{DeviceTrait, HostTrait};
        let id = output.id().ok()?;
        host.device_by_id(&format!("{id}.monitor").parse().ok()?)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = host;
        Some(output.clone())
    }
}

/// 取得の区切りの長さ（決めなければ `None` で OS に任せる）。
///
/// `PulseAudio` の既定は 2 秒ほどまとめて届くことがあり、マイクと同時に録るとそろえられない。
pub(crate) fn buffer_frames(device: &cpal::Device, rate: u32) -> Option<u32> {
    #[cfg(target_os = "linux")]
    {
        use cpal::traits::DeviceTrait;
        let id = device.id().ok()?;
        (id.host() == cpal::HostId::PulseAudio).then_some(rate / 50)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (device, rate);
        None
    }
}
