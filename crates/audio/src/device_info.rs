//! 入力デバイスの情報（デバイス機能が無い構成でも型は使う）。

/// 入力デバイス。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputDevice {
    /// 保存して次回も同じデバイスを選ぶための ID。
    pub id: String,
    pub name: String,
    pub is_default: bool,
    /// 既定の録音形式のチャンネル数とサンプルレート（取得できなければ無し。診断用）。
    pub channels: Option<u16>,
    pub sample_rate: Option<u32>,
    /// PC の出力音の取得（ループバック）。ID は [`LOOPBACK_PREFIX`] で始まる。
    pub loopback: bool,
}

/// PC の出力音（ループバック）を取れる OS か。Windows（WASAPI）と macOS 14.6 以降（CoreAudio）。
pub const LOOPBACK_SUPPORTED: bool = cfg!(any(target_os = "windows", target_os = "macos"));

/// PC の出力音（ループバック）を表す入力の ID の頭。続きは出力デバイスの ID か `default`。
pub const LOOPBACK_PREFIX: &str = "loopback:";
/// 既定の出力デバイスの音を取る ID。
pub const LOOPBACK_DEFAULT: &str = "loopback:default";

/// ID がループバックなら、出力デバイスの ID（既定の出力なら `None`）。
pub fn loopback_target(id: &str) -> Option<Option<&str>> {
    let rest = id.strip_prefix(LOOPBACK_PREFIX)?;
    Some((rest != "default").then_some(rest))
}

/// ループバックで音が来ないあいだに無音で埋めるフレーム数。
///
/// WASAPI のループバックは、何も再生していないあいだ音声を届けない。録音の時間軸（ASR の時刻）を保つため、
/// 開始からの経過時間に対して `slack` より遅れていたら、その差を無音で埋める。
pub fn loopback_silence_deficit(
    elapsed: std::time::Duration,
    rate: u32,
    emitted_frames: u64,
    slack: std::time::Duration,
) -> u64 {
    let rate = u128::from(rate);
    let expected = elapsed.as_micros() * rate / 1_000_000;
    let slack = slack.as_micros() * rate / 1_000_000;
    let emitted = u128::from(emitted_frames);
    // 埋めるのは「経過 − 揺らぎ」まで。遅れて届いた本物の音が、先に埋めた無音の後ろへ
    // 足されて時間軸が壁時計より伸びないよう、揺らぎの幅を残しておく（S1-003）。
    // 遅れが揺らぎの 2 倍を越えたら埋める（埋めた直後に少しずつ埋め直さない）。
    if expected > emitted + 2 * slack {
        u64::try_from(expected - slack - emitted).unwrap_or(u64::MAX)
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn loopback_ids_name_the_output_device() {
        assert_eq!(loopback_target(LOOPBACK_DEFAULT), Some(None));
        assert_eq!(
            loopback_target("loopback:{0.0.0.1}"),
            Some(Some("{0.0.0.1}"))
        );
        assert_eq!(loopback_target("{0.0.1.1}"), None);
    }

    #[test]
    fn silence_fills_only_beyond_the_slack() {
        let slack = Duration::from_millis(200);
        // 1 秒経って 0.9 秒ぶん届いている: 揺らぎの範囲なので埋めない
        assert_eq!(
            loopback_silence_deficit(Duration::from_secs(1), 48_000, 43_200, slack),
            0
        );
        // 1 秒経って何も届いていない: 揺らぎの幅を残して 0.8 秒ぶん埋める
        assert_eq!(
            loopback_silence_deficit(Duration::from_secs(1), 48_000, 0, slack),
            38_400
        );
        // 1 秒経って 0.65 秒ぶん: 揺らぎの 2 倍以内なので、まだ埋めない
        assert_eq!(
            loopback_silence_deficit(Duration::from_secs(1), 48_000, 31_200, slack),
            0
        );
        // 先に進んでいるときは埋めない
        assert_eq!(
            loopback_silence_deficit(Duration::from_secs(1), 48_000, 60_000, slack),
            0
        );
    }
}
