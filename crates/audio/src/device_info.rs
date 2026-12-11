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
}
