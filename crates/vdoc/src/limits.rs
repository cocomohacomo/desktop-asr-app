//! 読み込みの安全上限（16.34.17）。値はここで一元管理し、テストで境界を確かめる。
//!
//! 想定する最大のデータ: 24 時間・48 kHz・8 チャンネル・32 bit の WAV（約 66 GB）と、
//! その文字起こし（数十万 Segment）。上限はそれを妨げず、展開爆弾を止められる値にしている。

/// 読み込みの上限。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// ZIP のエントリ数。
    pub max_entries: usize,
    /// エントリ名のバイト数。
    pub max_name_bytes: usize,
    /// 音声エントリの大きさ。
    pub max_audio_bytes: u64,
    /// 音声以外（JSON など）の 1 エントリの展開後の大きさ。
    pub max_entry_bytes: u64,
    /// 音声以外の展開後の合計。
    pub max_total_bytes: u64,
    /// 圧縮エントリの展開後 / 圧縮後 の最大の比（`ratio_floor_bytes` より大きいものだけ）。
    pub max_ratio: u64,
    pub ratio_floor_bytes: u64,
    /// JSON の入れ子の深さ。
    pub max_json_depth: usize,
    /// 1 つの配列の要素数（Segment・Chunk など）。
    pub max_array_items: usize,
    /// 1 つの文字列の長さ（バイト）。
    pub max_string_bytes: usize,
    /// 保存履歴の件数（書くのは最大 10 件。他のアプリが書いたものも読めるよう余裕を持たせる）。
    pub max_revisions: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_entries: 10_000,
            max_name_bytes: 255,
            max_audio_bytes: 128 << 30,
            max_entry_bytes: 512 << 20,
            max_total_bytes: 2 << 30,
            max_ratio: 1_000,
            ratio_floor_bytes: 1 << 20,
            max_json_depth: 32,
            max_array_items: 5_000_000,
            max_string_bytes: 16 << 20,
            max_revisions: 1_000,
        }
    }
}
