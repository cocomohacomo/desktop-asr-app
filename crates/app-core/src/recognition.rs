//! 認識結果の文書への反映（ロードマップ P3）。
//!
//! - ASR は [`Recognizer`] の背後に置く（製品は `asr_adapter::LiveEngine`、試験は Mock）。
//!   ネイティブの型は Adapter の外へ出ず、ここでは写し取った [`AsrEvent`] だけを扱う。
//! - Final は届いた順に Chunk と Segment として文書へ加える（Undo の対象にしない）。
//!   Chunk はパディング込みの区間、Segment は発話そのものの区間（asr-performance-plan §4.4）。
//! - チャンネルを分けた認識（`separate`・`array`）では、同時に話した発話が別々の Final になり、時間が
//!   重なる・前後して届く。Segment はそれぞれの区間のまま開始の順に並べ、Chunk は重ねない。
//! - 文字時刻は `raw_text` の文字ごとに届く。表示本文の書記素と一致する文字だけに付け、
//!   句読点・正規化で変わった文字は時刻なしにする（比例配分しない。基本仕様 §16.34.6）。
//! - Job を取り消した後に届いたイベントは反映しない（世代の無効化）。

use audio::AudioSource;
use messages::tr;
use std::collections::BTreeMap;
use std::sync::Arc;

use asr_adapter::{AsrEvent, Delivery, EventKind, FeedStats, MICROPHONE_SPEAKER};
use contract::{
    AudioInfo, CommandResult, CoreEvent, Id16, NoticeLevel, PartialView, RejectCode, SamplePos,
};
use domain::recognition::created_ids;
use domain::{
    CharAlignment, Chunk, ChunkId, Generation, JobId, SamplePosition, SampleRange, SampleRate,
    Segment, SegmentId, SpeakerId, TimePrecision, TranscriptChar, TranscriptDocument, text,
};

use crate::core::{Core, SpeakerEntry};
use crate::speaker_fix::SpokenFinals;
use crate::text_match::unchanged;

/// これ以上欠けたら知らせる（秒）。
const LOST_HEAD_NOTICE_SEC: f64 = 0.05;
/// 本文で選んだ範囲の前後に足して聞かせる音（ミリ秒）。結果のうち足した分の文字は使わない。
const CONTEXT_MILLISECONDS: u64 = 1500;

/// 認識器（ライブエンジン）。操作はすべて待たずに戻るか、短時間で戻ること。
pub trait Recognizer: Send + Sync {
    /// 新しい会議として時間軸を 0 から始める（以前のイベントは届かなくなる）。
    fn new_session(&self) -> Result<(), String>;
    /// [`Self::new_session`] と同じだが、以後のイベントの時刻は `seconds` から始まる
    /// （止めた文字起こしの続きで、音声の途中から渡すとき）。
    fn new_session_at(&self, seconds: f64) -> Result<(), String> {
        if seconds > 0.0 {
            return Err(tr!("appRecognition.newSessionAt").into());
        }
        self.new_session()
    }
    /// 16 kHz mono の PCM を渡す。未処理が上限を超えていれば減るまで待つ（ファイルの認識向け）。
    fn feed(&self, samples: Vec<f32>) -> Result<(), String>;
    /// 時刻のそろった多チャンネルの 16 kHz PCM（`channels` チャンネルのインターリーブ）を渡す。
    /// 待ち方は [`Self::feed`] と同じ。既定は平均して mono で渡す（多チャンネルを扱えない認識器）。
    fn feed_channels(&self, interleaved: Vec<f32>, channels: u16) -> Result<(), String> {
        self.feed(mix_down(&interleaved, channels))
    }
    /// 多チャンネルの音声を [`Self::feed_channels`] で分けたまま渡すべきか。
    fn keeps_channels(&self) -> bool {
        false
    }
    /// 直近の認識でライブラリが選んだ入力の扱い（`input_mode_used`）。確定を待った後に呼ぶ。
    fn input_mode_used(&self) -> Option<String> {
        None
    }
    /// 次の `new_session` だけ、多チャンネル入力の扱いを `mode`（[`Self::input_mode_used`] の値）にする。
    fn set_next_input_mode(&self, mode: &str) {
        let _ = mode;
    }
    /// 次の `new_session` だけ、Web会議の音声（チャンネル 0 がマイク、1 が PC の音）として認識する。
    /// マイクの発話の話者 ID は [`asr_adapter::MICROPHONE_SPEAKER`] になる。
    fn set_next_meeting(&self) {}
    /// 録音から多チャンネル（インターリーブ）を渡す。待ち方は [`Self::feed_live`] と同じ。
    fn feed_live_channels(&self, interleaved: Vec<f32>, channels: u16) -> Result<(), String> {
        self.feed_live(mix_down(&interleaved, channels))
    }
    /// 録音から渡す。決して待たず、追いつかなければ渡さずに失敗を返す（録音を止めない）。
    fn feed_live(&self, samples: Vec<f32>) -> Result<(), String> {
        self.feed(samples)
    }
    /// Wait until callbacks already accepted by the adapter have completed delivery.
    /// Does not flush audio or create new Finals. Mock recognizers may keep the default no-op.
    fn drain_events(&self) {}

    /// 溜まった発話を確定させ、Final が出し切られるまで待つ。
    fn finish(&self) -> Result<(), String>;
    /// 取り消す。以後、今の発話のイベントは届かない。待たない。
    fn cancel(&self) -> Result<(), String>;
    /// 声紋ストアが変わった: 今すぐ読み直す（声紋識別が無効なら何もしない）。
    /// エンジンは新しい会議のときにも自分で読み直す。
    fn reload_voiceprints(&self) {}
    /// 途中の文字（Partial）を計算するかを切り替える。待たない。認識の途中でも効く。
    fn set_partials(&self, enabled: bool) {
        let _ = enabled;
    }
    /// ホットワードを置き換える（次の確定から効く）。モデルが書けず使われない語を返す。
    /// エンジンの準備が終わるまで待つことがあるので、アクターのスレッドからは呼ばない。
    fn set_hotwords(&self, terms: &[String]) -> Result<Vec<String>, String> {
        let _ = terms;
        Err(tr!("appRecognition.setHotwords").into())
    }
    /// `EventPump` の配送待ち統計。Mock 等では未提供でもよい。
    fn delivery_stats(&self) -> Option<FeedStats> {
        None
    }
    /// まだ認識していない音声の長さ（秒）。バッチの優先制御が画面の処理の遅れを見る。
    fn backlog_sec(&self) -> Option<f64> {
        None
    }
    /// 声紋をパスフレーズで封印したファイルに書き出す（声紋のバックアップ）。
    fn export_voiceprints(&self, path: &std::path::Path, passphrase: &str) -> Result<(), String> {
        let _ = (path, passphrase);
        Err(tr!("appRecognition.exportVoiceprints").into())
    }
    /// パスフレーズで封印した声紋を取り込み、声紋ストアへ書く（置き換え）。
    fn import_voiceprints(&self, path: &std::path::Path, passphrase: &str) -> Result<(), String> {
        let _ = (path, passphrase);
        Err(tr!("appRecognition.exportVoiceprints").into())
    }
}

/// インターリーブの多チャンネルを平均して mono にする。
#[must_use]
pub fn mix_down(interleaved: &[f32], channels: u16) -> Vec<f32> {
    let channels = usize::from(channels.max(1));
    if channels == 1 {
        return interleaved.to_vec();
    }
    #[allow(clippy::cast_precision_loss)]
    let gain = 1.0 / channels as f32;
    interleaved
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() * gain)
        .collect()
}

impl Recognizer for asr_adapter::LiveEngine {
    fn new_session(&self) -> Result<(), String> {
        asr_adapter::LiveEngine::new_session(self).map_err(|e| e.to_string())
    }

    fn new_session_at(&self, seconds: f64) -> Result<(), String> {
        asr_adapter::LiveEngine::new_session_at(self, seconds).map_err(|e| e.to_string())
    }

    fn feed(&self, samples: Vec<f32>) -> Result<(), String> {
        self.feed_owned(samples).map_err(|e| e.to_string())
    }

    fn feed_live(&self, samples: Vec<f32>) -> Result<(), String> {
        self.try_feed_owned(samples).map_err(|e| e.to_string())
    }

    /// 混ぜて認識するとき（mix）も分けたまま渡す。先に平均すると、左右が逆につながった入力では声が
    /// 打ち消し合って消える。ライブラリは逆のチャンネルを直してから混ぜる。
    fn keeps_channels(&self) -> bool {
        true
    }

    fn input_mode_used(&self) -> Option<String> {
        let stats = self.call(|engine| engine.stats()).ok()?;
        stats.get("input_mode_used")?.as_str().map(str::to_owned)
    }

    fn set_next_input_mode(&self, mode: &str) {
        asr_adapter::LiveEngine::set_next_input_mode(self, mode);
    }

    fn set_next_meeting(&self) {
        asr_adapter::LiveEngine::set_next_meeting(self);
    }

    fn feed_channels(&self, interleaved: Vec<f32>, channels: u16) -> Result<(), String> {
        self.feed_interleaved(interleaved, channels)
            .map_err(|e| e.to_string())
    }

    fn feed_live_channels(&self, interleaved: Vec<f32>, channels: u16) -> Result<(), String> {
        self.try_feed_interleaved(interleaved, channels)
            .map_err(|e| e.to_string())
    }

    fn drain_events(&self) {
        asr_adapter::LiveEngine::drain_events(self);
    }

    fn finish(&self) -> Result<(), String> {
        asr_adapter::LiveEngine::finish(self).map_err(|e| e.to_string())
    }

    fn cancel(&self) -> Result<(), String> {
        asr_adapter::LiveEngine::cancel(self).map_err(|e| e.to_string())
    }

    fn reload_voiceprints(&self) {
        // 声紋識別が無効なエンジンは失敗を返すが、その場合は読み直す必要がない。
        let _ = self.voiceprint_reload();
    }

    fn set_partials(&self, enabled: bool) {
        self.post_partials(enabled);
    }

    fn set_hotwords(&self, terms: &[String]) -> Result<Vec<String>, String> {
        self.replace_hotwords(terms.to_vec())
            .map_err(|e| e.to_string())
    }

    fn backlog_sec(&self) -> Option<f64> {
        let stats = self.stats();
        Some(stats.queued_sec() + stats.engine_pending_sec)
    }

    fn delivery_stats(&self) -> Option<FeedStats> {
        Some(self.stats())
    }

    fn export_voiceprints(&self, path: &std::path::Path, passphrase: &str) -> Result<(), String> {
        asr_adapter::LiveEngine::export_voiceprints(self, path.to_owned(), passphrase.to_owned())
            .map_err(|e| e.to_string())
    }

    fn import_voiceprints(&self, path: &std::path::Path, passphrase: &str) -> Result<(), String> {
        asr_adapter::LiveEngine::import_voiceprints(self, path.to_owned(), passphrase.to_owned())
            .map_err(|e| e.to_string())
    }
}

/// 文書の音声。時間軸は元の音声のサンプルレート・フレーム数で数える。
#[derive(Debug, Clone)]
pub struct AudioTrack {
    pub source: AudioSource,
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: u64,
    /// 認識の入力（16 kHz mono）をメモリに持つ場合（元の音声も 16 kHz のときだけ）。無ければ `source` から読む。
    pub asr_samples: Option<Arc<[f32]>>,
}

impl AudioTrack {
    /// 16 kHz mono の音声から作る（試験・既に 16 kHz の音声用）。
    pub fn from_16k_mono(path: impl Into<String>, samples: Arc<[f32]>) -> Self {
        Self {
            source: AudioSource::file(path.into()),
            sample_rate: audio::TARGET_RATE,
            channels: 1,
            frames: samples.len() as u64,
            asr_samples: Some(samples),
        }
    }

    /// 音声ファイル・録音ジャーナルの形式だけを調べて作る（中身は認識・再生のときに少しずつ読む）。
    pub fn open(path: &str) -> Result<Self, String> {
        Self::open_source(AudioSource::file(path))
    }

    /// 読み出し元（.vdoc 内の音声など）の形式だけを調べて作る。
    pub fn open_source(source: AudioSource) -> Result<Self, String> {
        let reader = audio::open_source(&source).map_err(|e| e.to_string())?;
        Ok(Self {
            source,
            sample_rate: reader.sample_rate(),
            channels: reader.channels(),
            frames: reader.frames(),
            asr_samples: None,
        })
    }

    /// 保存した記録の音声を開く。長さが記録と違えば `None`（別の音声か、壊れている）。
    ///
    /// 長さの書かれていない MP3・AAC は、以前の版では推定した長さで記録されている。数えた長さが違っても
    /// 同じ音声なので開き、長い方を使う（末尾まで扱え、記録済みの区間も音声の外に出ない）。
    pub(crate) fn open_recorded(source: AudioSource, frames: u64) -> Result<Option<Self>, String> {
        let reader = audio::open_source(&source).map_err(|e| e.to_string())?;
        if reader.frames() != frames && !reader.length_counted() {
            return Ok(None);
        }
        Ok(Some(Self {
            source,
            sample_rate: reader.sample_rate(),
            channels: reader.channels(),
            frames: reader.frames().max(frames),
            asr_samples: None,
        }))
    }

    /// 音声の `[start, end)`（元の音声のフレーム）を認識の入力にする。
    pub(crate) fn input_range(&self, start: u64, end: u64) -> RecognitionInput {
        // メモリ上の 16 kHz mono は元の音声と同じ時間軸。
        let samples = self.asr_samples.as_ref().and_then(|samples| {
            let range = usize::try_from(start).ok()?..usize::try_from(end).ok()?;
            Some(RecognitionInput::Samples(samples.get(range)?.into()))
        });
        samples.unwrap_or_else(|| RecognitionInput::FileRange {
            source: self.source.clone(),
            start,
            end,
        })
    }

    /// `range` の前後に、聞かせるための音を足した範囲（音声の端まで）。
    pub(crate) fn with_context(&self, range: SampleRange) -> Option<SampleRange> {
        let context = u64::from(self.sample_rate) * CONTEXT_MILLISECONDS / 1000;
        SampleRange::new(
            range.start().0.saturating_sub(context),
            (range.end().0 + context).min(self.frames),
        )
    }

    pub fn info(&self) -> AudioInfo {
        AudioInfo {
            sample_rate: self.sample_rate,
            channels: self.channels,
            total_samples: SamplePos(self.frames),
        }
    }
}

/// ライブエンジンの状態。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineAvailability {
    /// ライブラリが見つからない等で使えない。
    Unavailable(String),
    Preparing,
    Ready,
    Failed(String),
}

/// 実行中の認識Job。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveJob {
    pub id: JobId,
    pub generation: Generation,
    pub cancelling: bool,
}

/// 認識の状態（Core が持つ）。
#[derive(Debug)]
pub struct RecognitionState {
    pub engine: EngineAvailability,
    pub audio: Option<AudioTrack>,
    /// `audio` の認識でライブラリが選んだ入力の扱い（この音声をまだ認識していなければ無い）。
    pub(crate) audio_input_mode: Option<String>,
    /// `audio` は今回録った Web会議の音声（左がマイク、右が PC の音）。
    pub(crate) audio_meeting: bool,
    pub job: Option<ActiveJob>,
    generation: Generation,
    /// ライブラリの話者ID（`spk_0` 等）→ 文書の話者。
    pub(crate) speakers: Vec<(String, SpeakerId)>,
    /// `speakers` のうち、そのセッションでしか通じない話者ID（声紋で識別した話者は含まない）。
    session_labels: Vec<String>,
    /// 名前が届く前に「話者N」として作った話者と、そのとき付けた名前。
    numbered: Vec<(SpeakerId, String)>,
    /// 実行中の Job が音声ファイル全体の文字起こし（録音中の認識・再認識ではない）か。
    whole_file: bool,
    /// 表示中の Partial（入力チャンネルごと）。
    partials: BTreeMap<i32, String>,
    /// 今の認識で反映した Final（話者の付け直しと、同時発話の並びに使う）。
    pub(crate) spoken: SpokenFinals,
    /// チャンネルごとの、反映した Final の終わり（同じチャンネルの発話は重ならない）。
    lanes: BTreeMap<i32, u64>,
    /// 今の認識を始めた位置（まだ Final の無いチャンネルの `lanes` の代わり）。
    lane_floor: u64,
    /// 実行中の Job が再認識なら、その計画と届いた Final（完了まで文書へ反映しない）。
    pub(crate) rerecognition: Option<crate::rerecognition::ReRecognition>,
    /// 発話の文字だけを差し替える再認識（分けた発話・選んだ範囲）。
    pub(crate) text: crate::text_recognition::TextRecognitions,
}

/// Web会議のマイクの話者に付ける名前。
fn microphone_name() -> &'static str {
    tr!("appRecognition.microphoneName")
}

impl RecognitionState {
    pub(crate) fn speaker_of(&self, label: &str) -> Option<SpeakerId> {
        self.speakers
            .iter()
            .find(|(l, _)| l == label)
            .map(|(_, id)| *id)
    }

    /// 新しい認識を `from`（音声のフレーム）から始める。
    pub(crate) fn start_lanes(&mut self, from: u64) {
        self.spoken = SpokenFinals::default();
        self.lanes.clear();
        self.lane_floor = from;
    }

    fn lane_end(&self, channel: i32) -> u64 {
        self.lanes.get(&channel).copied().unwrap_or(self.lane_floor)
    }

    /// ライブラリの話者ID との対応を忘れる（別の文書になった）。
    pub(crate) fn clear_speaker_map(&mut self) {
        self.speakers.clear();
        self.session_labels.clear();
        self.numbered.clear();
        self.text.clear();
    }

    /// 新しいセッションでは意味が変わる話者ID との対応だけを忘れる（同じ文書の続き）。
    /// 忘れないと、止める前の話者に別の人の発話が付く。
    pub(crate) fn forget_session_speakers(&mut self) {
        let labels = std::mem::take(&mut self.session_labels);
        self.speakers.retain(|(label, _)| !labels.contains(label));
    }
}

impl Default for RecognitionState {
    fn default() -> Self {
        Self {
            engine: EngineAvailability::Unavailable(tr!("appRecognition.default").into()),
            audio: None,
            audio_input_mode: None,
            audio_meeting: false,
            job: None,
            generation: Generation::INITIAL,
            speakers: Vec::new(),
            session_labels: Vec::new(),
            numbered: Vec::new(),
            whole_file: false,
            partials: BTreeMap::new(),
            spoken: SpokenFinals::default(),
            lanes: BTreeMap::new(),
            lane_floor: 0,
            rerecognition: None,
            text: crate::text_recognition::TextRecognitions::default(),
        }
    }
}

/// 開始した Job、入力音声、開始時のイベント。
pub type StartedJob = (ActiveJob, RecognitionInput, Vec<CoreEvent>);

/// 認識の入力。
#[derive(Debug, Clone)]
pub enum RecognitionInput {
    /// 16 kHz mono の音声（メモリ上）。
    Samples(Arc<[f32]>),
    /// 音声ファイル・録音ジャーナル。先頭から順に読み、16 kHz mono へ変換しながら渡す
    /// （全量をメモリに載せない, AT-001）。
    File(AudioSource),
    /// 音声ファイルの `[start, end)`（元の音声のフレーム）。再認識の入力。
    FileRange {
        source: AudioSource,
        start: u64,
        end: u64,
    },
    /// 止めた文字起こしの続き。`seconds` から後ろの音声を渡し、時刻は音声全体の軸で受け取る。
    /// `muted`（`rest` の先頭からのフレーム）は、もう本文があるので無音にして渡す。
    Continued {
        seconds: f64,
        rest: Box<RecognitionInput>,
        muted: Vec<(u64, u64)>,
    },
    /// 離れた所の音を、間に無音を挟んで 1 つのセッションで聞かせる（声を比べる）。
    Joined(Vec<RecognitionInput>),
}

/// 秒（ライブラリのセッション軸）→ サンプル位置。負は 0、音声長で頭打ち。
pub(crate) fn to_sample(seconds: f64, rate: u32, total: u64) -> u64 {
    if !seconds.is_finite() || seconds <= 0.0 {
        return 0;
    }
    // 有限かつ正であることは確認済み。u64 を超える値は飽和変換で頭打ちになる。
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let sample = (seconds * f64::from(rate)).round() as u64;
    sample.min(total)
}

/// Final の本文を書記素に分け、文字時刻と話者を付ける。
/// 時刻は `offset`（セッションの 0 秒に当たるサンプル位置）からの位置で、`total` で頭打ち。
pub(crate) fn final_chars(
    event: &AsrEvent,
    body: &str,
    (rate, offset, total): (u32, u64, u64),
    speaker: Option<SpeakerId>,
) -> Vec<TranscriptChar> {
    let graphemes = text::graphemes(body);
    let raw: Vec<char> = event.raw_text.as_deref().unwrap_or("").chars().collect();
    let times: Vec<u64> = if raw.len() == event.char_times.len() {
        event
            .char_times
            .iter()
            .map(|t| offset + to_sample(*t, rate, total))
            .collect()
    } else {
        Vec::new()
    };
    let aligned = align(&graphemes, &raw, &times);
    graphemes
        .iter()
        .zip(aligned)
        .map(|(g, at)| {
            TranscriptChar::new(*g)
                .with_alignment(at.map(CharAlignment::at))
                .with_speaker(speaker)
        })
        .collect()
}

/// 表示本文の書記素に、`raw_text` の文字時刻を対応づける。
///
/// 句読点・数字の書き換えなどで変わった文字は時刻なし。変わっていない文字は、
/// 前にどれだけ長い書き換え（二千二十五年→2025年）があっても時刻を保つ。
fn align(graphemes: &[&str], raw: &[char], times: &[u64]) -> Vec<Option<u64>> {
    if times.is_empty() {
        return vec![None; graphemes.len()];
    }
    let same = |raw: &char, grapheme: &&str| {
        let mut chars = grapheme.chars();
        chars.next() == Some(*raw) && chars.next().is_none()
    };
    unchanged(raw, graphemes, same)
        .into_iter()
        .map(|at| times.get(at?).copied())
        .collect()
}

/// Final の区間（パディング込み）と、その内側の発話そのものの区間。
///
/// 同じチャンネルの前の Final（`lane_end` まで）と重なる分は除く。残らなければ `None`。
/// 発話の区間を決められなければパディング込みの区間で代替する。
fn final_ranges(
    event: &AsrEvent,
    (rate, total): (u32, u64),
    lane_end: u64,
) -> Option<(SampleRange, SampleRange, TimePrecision)> {
    let at = |seconds| to_sample(seconds, rate, total);
    let start = at(event.t0).max(lane_end);
    let end = at(event.t1).max(at(event.speech_t1));
    let padded = SampleRange::new(start, end)?;
    let clamp = |s: u64| s.clamp(start, end);
    Some(
        match SampleRange::new(clamp(at(event.speech_t0)), clamp(at(event.speech_t1))) {
            Some(speech) => (padded, speech, TimePrecision::Segment),
            None => (padded, padded, TimePrecision::ChunkFallback),
        },
    )
}

/// 終わりから続く、`from` より先にある、利用者が作った Chunk の数（ふつうは 0）。
fn chunks_ahead(document: &TranscriptDocument, from: SamplePosition) -> usize {
    let mut ahead = document
        .chunks()
        .iter()
        .rev()
        .take_while(|c| c.range.end() > from)
        .peekable();
    if ahead.peek().is_none() {
        return 0;
    }
    let created = created_ids(document);
    ahead.take_while(|c| created.contains(&c.id.0)).count()
}

/// 文字起こしの済んだ終わり。利用者が先の方に作った Chunk は数えない。
fn recognized_until(document: &TranscriptDocument) -> u64 {
    let recognized = document.chunks().len() - chunks_ahead(document, SamplePosition(0));
    let last = recognized
        .checked_sub(1)
        .and_then(|i| document.chunks().get(i));
    last.map_or(0, |c| c.range.end().0)
}

/// `range` のうち、`chunks`（時刻順）の外の部分。
fn outside(range: SampleRange, chunks: &[Chunk]) -> Vec<SampleRange> {
    let mut from = range.start();
    let mut left = Vec::new();
    for chunk in chunks.iter().filter(|c| c.range.intersects(&range)) {
        left.extend(SampleRange::from_positions(from, chunk.range.start()));
        from = from.max(chunk.range.end());
    }
    left.extend(SampleRange::from_positions(from, range.end()));
    left
}

/// Final のために加える Chunk。Chunk どうしは重ねられないので、`padded` のうち
/// 最後の Chunk より後ろの部分だけにする（同時発話で先に届いた Final の Chunk に収まるなら無い）。
/// それでも発話 `speech` がどの Chunk にも掛からなければ、その隙間にも加える。
fn new_chunks(chunks: &[Chunk], padded: SampleRange, speech: SampleRange) -> Vec<SampleRange> {
    let covered = chunks.last().map_or(0, |c| c.range.end().0);
    let mut added: Vec<SampleRange> =
        SampleRange::new(padded.start().0.max(covered), padded.end().0)
            .into_iter()
            .collect();
    let touched = chunks
        .iter()
        .map(|c| c.range)
        .chain(added.iter().copied())
        .any(|range| range.intersects(&speech));
    if !touched {
        let next = chunks.partition_point(|c| c.range.end() <= speech.start());
        let before = next.checked_sub(1).map_or(0, |i| chunks[i].range.end().0);
        let after = chunks.get(next).map_or(u64::MAX, |c| c.range.start().0);
        added.extend(SampleRange::new(
            padded.start().0.max(before),
            padded.end().0.min(after),
        ));
    }
    added
}

impl Core {
    /// 保存済みの本文から、反映済みの Final が作った Segment を探し、文の段との対応と発話の記録を戻す。
    /// `from` は探し始める Chunk で、見つけた次の位置へ進める。話者 ID があるのに見つからなければ `false`。
    ///
    /// Final は、同じ区間の Segment か、終わりの位置が同じ Chunk の中の Segment になっている
    /// （Chunk の終わりは前の Chunk に左右されない。同時発話で他の Final の Chunk に収まるものは
    /// 自分の Chunk を持たないので、区間で探す）。
    pub(crate) fn restore_applied_final(&mut self, event: &AsrEvent, from: &mut usize) -> bool {
        let unlabeled = self
            .allowed_speaker(event.speaker.as_deref(), event.speaker_status.as_deref())
            .is_none();
        let document = self.document();
        let Some((padded, range, _)) = self.timeline().and_then(|timeline| {
            final_ranges(event, timeline, self.recognition.lane_end(event.channel))
        }) else {
            return unlabeled;
        };
        let chunks = document.chunks().get(*from..).unwrap_or_default();
        let chunk = chunks
            .iter()
            .position(|c| c.range.end() == padded.end() && c.range.start() >= padded.start());
        let segment = document
            .segments()
            .iter()
            .find(|s| s.range() == range && self.recognition.spoken.channel_of(s.id()).is_none())
            .or_else(|| {
                let range = chunks[chunk?].range;
                document
                    .segments()
                    .iter()
                    .find(|s| s.range().start() >= range.start() && s.range().end() <= range.end())
            })
            .cloned();
        if let Some(offset) = chunk {
            *from += offset + 1;
        }
        let Some(segment) = segment else {
            return unlabeled;
        };
        self.text_stage
            .record_final(event, segment.id(), segment.text());
        self.record_spoken(event, segment.id(), padded);
        true
    }

    /// 戻した発話の記録（付け直しの後の話者 ID）と本文の話者から、話者 ID の対応を戻す。
    /// 決められない話者 ID を返す。
    pub(crate) fn restore_speaker_labels(&mut self) -> Vec<String> {
        let mut unplaced = Vec::new();
        for spoken in self.recognition.spoken.finals.clone() {
            let Some(label) = spoken.label else {
                continue;
            };
            if self.recognition.speaker_of(&label).is_some() {
                continue;
            }
            let speaker = self
                .document()
                .segment(spoken.segment)
                .and_then(|s| s.chars().iter().find_map(|c| c.speaker));
            let Some(speaker) = speaker else {
                unplaced.push(label);
                continue;
            };
            if !spoken.named && label != MICROPHONE_SPEAKER {
                self.recognition.session_labels.push(label.clone());
            }
            self.recognition.speakers.push((label, speaker));
        }
        unplaced
    }

    /// 文書の音声の読み出し元（保存後は .vdoc 内の位置）。
    pub fn audio_source(&self) -> Option<&AudioSource> {
        self.recognition.audio.as_ref().map(|a| &a.source)
    }

    pub(crate) fn audio_info(&self) -> Option<AudioInfo> {
        if let Some(recording) = &self.recording {
            return Some(recording.info());
        }
        self.recognition.audio.as_ref().map(AudioTrack::info)
    }

    /// Final の時刻を写す時間軸（サンプルレート、上限フレーム数）。
    fn timeline(&self) -> Option<(u32, u64)> {
        if let Some(recording) = &self.recording {
            // 録音中は取得済み境界が後から届くので頭打ちにしない（ASR は取得済みの音声しか見ない）。
            return Some((recording.sample_rate, u64::MAX));
        }
        self.recognition
            .audio
            .as_ref()
            .map(|a| (a.sample_rate, a.frames))
    }

    /// ライブエンジンの状態を設定する（起動時: ライブラリの有無）。
    pub fn set_engine(&mut self, engine: EngineAvailability) -> Vec<CoreEvent> {
        self.recognition.engine = engine;
        vec![self.status_event()]
    }

    /// 音声を取り込み、新しい文書として始める（取り込み前の文書・Undo 履歴は捨てる）。
    pub fn import_audio(&mut self, track: AudioTrack) -> (CommandResult, Vec<CoreEvent>) {
        // 取り込みは新しいプロジェクトを始める（音声 1 件につき .vdoc 1 件, 3章）。
        if let Err(rejection) = self.check_project_switch(false) {
            return (rejection, Vec::new());
        }
        let Some(rate) = SampleRate::new(track.sample_rate) else {
            return (
                CommandResult::rejected(
                    RejectCode::FeatureUnavailable,
                    tr!("appRecognition.importAudio"),
                ),
                Vec::new(),
            );
        };
        self.imported(&track);
        self.set_audio(Some(track));
        let mut events = self.start_new_document(rate);
        events.push(self.status_event());
        events.push(self.project_event());
        (CommandResult::Accepted, events)
    }

    /// 取り込んだ音声の認識を始める。成功なら Job と入力音声を返す（供給はアクターが行う）。
    pub fn start_recognition(&mut self) -> Result<StartedJob, CommandResult> {
        match &self.recognition.engine {
            EngineAvailability::Unavailable(reason) | EngineAvailability::Failed(reason) => {
                return Err(CommandResult::rejected(
                    RejectCode::FeatureUnavailable,
                    tr!("appRecognition.startRecognition", reason = reason),
                ));
            }
            EngineAvailability::Preparing | EngineAvailability::Ready => {}
        }
        if self.recognition.job.is_some() || self.recording.is_some() {
            return Err(CommandResult::rejected(
                RejectCode::Locked,
                tr!("appRecognition.startRecognition2"),
            ));
        }
        if let Some(rejection) = self.trim_rejection() {
            return Err(rejection);
        }
        let Some(audio) = &self.recognition.audio else {
            return Err(CommandResult::rejected(
                RejectCode::NoTargetSegment,
                tr!("appRecognition.startRecognition3"),
            ));
        };
        let input = if self.document().segments().is_empty() {
            audio.asr_samples.clone().map_or_else(
                || RecognitionInput::File(audio.source.clone()),
                RecognitionInput::Samples,
            )
        } else if let Some(from) = self.resume_position() {
            self.rest_of_audio(audio, from)
        } else {
            // 認識済みの区間をやり直すのは Chunk 単位の再認識（P3-02）で行う。
            return Err(CommandResult::rejected(
                RejectCode::Locked,
                tr!("appRecognition.startRecognition4"),
            ));
        };
        self.recognition.forget_session_speakers();
        let job = self.new_job();
        self.recognition.whole_file = true;
        Ok((job, input, vec![self.status_event()]))
    }

    /// 途中で終わった文字起こしの続きを始める位置（音声のフレーム）。続きが無ければ `None`。
    ///
    /// 途中で終わったことは .vdoc の復旧情報（直近の認識）で分かるので、開き直しても続けられる。
    /// 止めた認識（`Cancelled`）と、落ちた後に記録をすべて反映した認識（`Interrupted`）が当たる。
    /// 反映が残っている間は、先に復旧しないと本文が前後するので続きにしない。
    ///
    /// 利用者が先の方に作った Chunk は飛び越さない（ADR-0002 I-26）。それしか無ければ、まだ一度も
    /// 文字起こししていないので、先頭から始める。
    pub(crate) fn resume_position(&self) -> Option<u64> {
        if self.recognition.job.is_some()
            || self.recording.is_some()
            || self.document().segments().is_empty()
        {
            return None;
        }
        let frames = self.recognition.audio.as_ref()?.frames;
        let from = recognized_until(self.document());
        if from == 0 {
            return Some(0);
        }
        let bindings = self.project_state().journal_recovery_bindings().ok()?;
        let last = bindings.last()?;
        let unfinished = match last.lifecycle {
            vdoc::RecoveryLifecycle::Cancelled => true,
            vdoc::RecoveryLifecycle::Interrupted => {
                let applied = self
                    .project_state()
                    .applied_event_sequence(&last.journal_id);
                applied.ok() == last.terminal_sequence
            }
            vdoc::RecoveryLifecycle::Active | vdoc::RecoveryLifecycle::Completed => false,
        };
        (unfinished && from < frames).then_some(from)
    }

    /// `from` から終わりまでの音声。
    fn rest_of_audio(&self, audio: &AudioTrack, from: u64) -> RecognitionInput {
        let segments = self.document().segments().iter().map(|s| s.range());
        let muted = segments
            .filter(|range| range.end().0 > from)
            .map(|range| {
                (
                    range.start().0.saturating_sub(from),
                    range.end().0.min(audio.frames).saturating_sub(from),
                )
            })
            .collect();
        #[allow(clippy::cast_precision_loss)]
        let seconds = from as f64 / f64::from(audio.sample_rate);
        RecognitionInput::Continued {
            seconds,
            rest: Box::new(audio.input_range(from, audio.frames)),
            muted,
        }
    }

    /// 画面から止められる文字起こし（音声ファイル全体）の Job。
    pub(crate) fn whole_file_job(&self) -> Option<Id16> {
        self.recognition
            .job
            .filter(|_| self.recognition.whole_file)
            .map(|job| Id16(job.id.to_string()))
    }

    /// 空の文書で始め直す（話者・Undo 履歴も捨てる）。
    pub(crate) fn start_new_document(&mut self, rate: SampleRate) -> Vec<CoreEvent> {
        self.recognition.clear_speaker_map();
        self.reset_playback();
        let mut events = self.reset(TranscriptDocument::empty(rate), Vec::new());
        events.push(self.playback_event());
        events
    }

    /// ライブエンジンを使える（準備中を含む）か。
    pub(crate) fn engine_availability(&self) -> &EngineAvailability {
        &self.recognition.engine
    }

    pub(crate) fn engine_usable(&self) -> bool {
        matches!(
            self.recognition.engine,
            EngineAvailability::Preparing | EngineAvailability::Ready
        )
    }

    /// 新しい世代の Job を作って実行中にする。
    pub(crate) fn new_job(&mut self) -> ActiveJob {
        self.recognition.generation = self.recognition.generation.next();
        let id = JobId(self.ids.new_id(&|_| false));
        let job = ActiveJob {
            id,
            generation: self.recognition.generation,
            cancelling: false,
        };
        self.recognition.job = Some(job);
        self.recognition.whole_file = false;
        let from = recognized_until(self.document());
        self.recognition.start_lanes(from);
        job
    }

    /// Job の取り消し。以後そのJobのイベントは反映しない。終了は [`Self::finish_job`] で確定する。
    pub fn cancel_job(&mut self, job: &Id16) -> (CommandResult, Vec<CoreEvent>) {
        match &mut self.recognition.job {
            Some(active) if active.id.to_string() == job.0 => {
                active.cancelling = true;
                let mut events = self.clear_partial();
                events.push(self.status_event());
                if self.recognition.rerecognition.is_some() {
                    events.push(self.lock_event());
                }
                (CommandResult::Accepted, events)
            }
            _ => (
                CommandResult::rejected(
                    RejectCode::NoTargetSegment,
                    tr!("appRecognition.cancelJob"),
                ),
                Vec::new(),
            ),
        }
    }

    /// Job の終了（供給と確定が終わった、または取り消しが完了した）。
    pub fn finish_job(&mut self, job: JobId, error: Option<String>) -> Vec<CoreEvent> {
        if self.recognition.job.map(|j| j.id) != Some(job) {
            return Vec::new();
        }
        if self.recognition.rerecognition.is_some() {
            return self.with_save_state_events(|core| core.finish_rerecognition(error));
        }
        if self.recognition.text.is_running() {
            return self.with_save_state_events(|core| core.finish_text_recognition(error));
        }
        let mut events = self.clear_partial();
        let stopped =
            self.recognition.whole_file && self.recognition.job.is_some_and(|j| j.cancelling);
        self.recognition.job = None;
        events.push(self.status_event());
        if stopped && error.is_none() {
            events.push(CoreEvent::Notice {
                level: NoticeLevel::Info,
                code: "recognitionStopped".into(),
                message: if self.document().segments().is_empty() {
                    tr!("appRecognition.finishJob")
                } else {
                    tr!("appRecognition.finishJob2")
                }
                .into(),
            });
        }
        if let Some(message) = error {
            events.push(CoreEvent::Notice {
                level: NoticeLevel::Error,
                code: "asrFailed".into(),
                message: tr!("appRecognition.finishJob3", message = message),
            });
        }
        events
    }

    /// Adapter から届いたものを反映する。
    pub fn apply_delivery(&mut self, delivery: Delivery) -> Vec<CoreEvent> {
        self.with_save_state_events(|core| core.apply_delivery_inner(delivery))
    }

    fn apply_delivery_inner(&mut self, delivery: Delivery) -> Vec<CoreEvent> {
        match delivery {
            Delivery::Ready(info) => {
                self.recognition.engine = EngineAvailability::Ready;
                let mut events = vec![self.status_event()];
                let mut warnings = info.init_warnings;
                if crate::voiceprint::take_other_model(&mut warnings) {
                    events.push(CoreEvent::Notice {
                        level: NoticeLevel::Warning,
                        code: "voiceprintOtherModel".into(),
                        message: tr!("appRecognition.voiceprintOtherModel").into(),
                    });
                }
                if !warnings.is_empty() {
                    events.push(CoreEvent::Notice {
                        level: NoticeLevel::Warning,
                        code: "asrInitWarnings".into(),
                        message: tr!(
                            "appRecognition.applyDeliveryInner",
                            join = warnings.join("; ")
                        ),
                    });
                }
                events
            }
            Delivery::Failed(error) => {
                self.recognition.engine = EngineAvailability::Failed(error.to_string());
                vec![self.status_event()]
            }
            Delivery::Partial(event) => self.apply_partial(&event),
            Delivery::Event(event) if event.kind == EventKind::Final => self.apply_final(&event),
            Delivery::Event(event)
                if matches!(event.kind, EventKind::Normalized | EventKind::Correction) =>
            {
                self.apply_text_event(&event)
            }
            Delivery::Event(event) if event.kind == EventKind::Relabel => {
                self.apply_relabel(&event)
            }
            Delivery::Event(_) => Vec::new(),
            Delivery::InputLost { samples, reason } => vec![self.asr_input_lost(samples, &reason)],
        }
    }

    /// 音声の一部を認識に渡せなかった。音声そのものは残っているので再認識で補える
    /// （録音なら終わった後に自動で行う。音声ファイルの文字起こしは利用者が範囲を選ぶ）。
    fn asr_input_lost(&self, samples: u64, reason: &str) -> CoreEvent {
        #[allow(clippy::cast_precision_loss)]
        let seconds = samples as f64 / asr_adapter::SAMPLE_RATE as f64;
        CoreEvent::Notice {
            level: NoticeLevel::Warning,
            code: "asrInputLost".into(),
            message: if self.recognition.whole_file {
                tr!(
                    "appRecognition.asrInputLost",
                    seconds = format_args!("{:.1}", seconds),
                    reason = reason
                )
            } else {
                tr!(
                    "appRecognition.asrInputLost2",
                    seconds = format_args!("{:.1}", seconds),
                    reason = reason
                )
            },
        }
    }

    pub(crate) fn current_job(&self) -> Option<ActiveJob> {
        self.recognition.job.filter(|j| !j.cancelling)
    }

    /// Durable callbacks accepted before cancellation remain applicable until the feeder's
    /// final drain completes. Unlike UI/current-job queries, this preserves the cancelling job.
    pub(crate) fn current_job_for_journal(&self) -> Option<ActiveJob> {
        self.recognition.job
    }

    fn apply_partial(&mut self, event: &AsrEvent) -> Vec<CoreEvent> {
        let Some(job) = self.current_job() else {
            return Vec::new();
        };
        // 再認識の途中結果は見せない（正常完了まで確定データにも表示にも出さない, 7章）。
        if self.recognition.rerecognition.is_some() || self.recognition.text.is_running() {
            return Vec::new();
        }
        // 認識経過表示を無効にする前に計算された分は出さない。
        if !self.settings.live_partials {
            return Vec::new();
        }
        // 空の Partial は「途中結果なし」（発話の確定直後など）。
        if event.text.trim().is_empty() {
            return self.clear_channel_partial(event.channel);
        }
        self.recognition
            .partials
            .insert(event.channel, event.text.clone());
        self.partial_event(job).into_iter().collect()
    }

    /// 表示中の Partial。無ければ `None`。
    fn partial_event(&self, job: ActiveJob) -> Option<CoreEvent> {
        let mut texts = self.recognition.partials.values().cloned();
        Some(CoreEvent::PartialUpdated {
            partial: PartialView {
                job_id: Id16(job.id.to_string()),
                generation: job.generation.0,
                anchor_after_segment_id: self
                    .document()
                    .segments()
                    .last()
                    .map(|s| Id16(s.id().to_string())),
                text: texts.next()?,
                others: texts.collect(),
            },
        })
    }

    /// 1 つのチャンネルの Partial を消す（ほかのチャンネルの途中結果は残す）。
    fn clear_channel_partial(&mut self, channel: i32) -> Vec<CoreEvent> {
        let Some(job) = self.recognition.job else {
            return Vec::new();
        };
        if self.recognition.partials.remove(&channel).is_none() {
            return Vec::new();
        }
        vec![
            self.partial_event(job)
                .unwrap_or_else(|| CoreEvent::PartialCleared {
                    job_id: Id16(job.id.to_string()),
                }),
        ]
    }

    pub(crate) fn clear_partial(&mut self) -> Vec<CoreEvent> {
        let shown = !std::mem::take(&mut self.recognition.partials).is_empty();
        match self.recognition.job {
            Some(job) if shown => {
                vec![CoreEvent::PartialCleared {
                    job_id: Id16(job.id.to_string()),
                }]
            }
            _ => Vec::new(),
        }
    }

    /// 文書にいる、Web会議のマイクの話者（名前を変えていなければ見つかる）。
    pub(crate) fn microphone_speaker(&self) -> Option<SpeakerId> {
        self.recognition.speaker_of(MICROPHONE_SPEAKER).or_else(|| {
            let mut speakers = self.speakers().iter();
            speakers.find(|s| s.name == microphone_name()).map(|s| s.id)
        })
    }

    pub(crate) fn speaker_for(
        &mut self,
        label: Option<&str>,
        name: Option<&str>,
    ) -> Option<SpeakerId> {
        let label = label?;
        if let Some(id) = self.recognition.speaker_of(label) {
            if let Some(name) = name {
                self.name_numbered_speaker(label, id, name);
            }
            return Some(id);
        }
        let microphone = label == MICROPHONE_SPEAKER;
        if microphone && let Some(id) = self.microphone_speaker() {
            // 続きの認識・開き直した文書でも同じ人。
            self.recognition.speakers.push((label.to_owned(), id));
            return Some(id);
        }
        let taken: Vec<SpeakerId> = self.speakers().iter().map(|s| s.id).collect();
        let id = SpeakerId(self.ids.new_id(&|id| taken.iter().any(|t| t.0 == id)));
        // 続きから始めたときは、止める前の話者と同じ名前にしない。
        let known = &self.recognition.speakers;
        let mut number = known
            .iter()
            .filter(|(label, _)| label != MICROPHONE_SPEAKER)
            .count()
            + 1;
        while crate::speakers::number_taken(self.speakers(), number) {
            number += 1;
        }
        self.recognition.speakers.push((label.to_owned(), id));
        if name.is_none() && !microphone {
            self.recognition.session_labels.push(label.to_owned());
        }
        let name = match name {
            _ if microphone => microphone_name().to_owned(),
            Some(name) => name.to_owned(),
            None => {
                let name = tr!("appRecognition.speakerFor", number = number);
                self.recognition.numbered.push((id, name.clone()));
                name
            }
        };
        self.add_speaker(SpeakerEntry {
            id,
            name,
            role: None,
        });
        Some(id)
    }

    /// 登録した人の最初の発話は、短いなどで声から決められず、名前の無いまま届くことがある。
    /// 後から名前が届いたら「話者N」を置き換える（利用者が変えた名前はそのまま）。
    fn name_numbered_speaker(&mut self, label: &str, id: SpeakerId, name: &str) {
        let Some(at) = self.recognition.numbered.iter().position(|(n, _)| *n == id) else {
            return;
        };
        let (_, given) = self.recognition.numbered.swap_remove(at);
        // 名前の付いた話者 ID は、次のセッションでも同じ人を指す。
        self.recognition.session_labels.retain(|l| l != label);
        self.replace_speaker_name(id, &given, name);
    }

    /// Final を文書のどこに入れるか。開始時刻の順にする。並べ替えるのは、今の認識で別のチャンネルから
    /// 先に届いた発話とだけ（同じチャンネルの発話と、利用者が作った並びは越えない）。
    fn final_position(&self, channel: i32, range: SampleRange) -> usize {
        let segments = self.document().segments();
        let later = segments
            .iter()
            .rev()
            .take_while(|s| {
                s.range().start() > range.start()
                    && self
                        .recognition
                        .spoken
                        .channel_of(s.id())
                        .is_none_or(|other| other != channel)
            })
            .count();
        segments.len() - later
    }

    fn record_spoken(&mut self, event: &AsrEvent, segment: SegmentId, padded: SampleRange) {
        let label = self
            .allowed_speaker(event.speaker.as_deref(), event.speaker_status.as_deref())
            .map(str::to_owned);
        self.recognition
            .spoken
            .record(event, segment, label.as_deref());
        self.recognition.lanes.insert(event.channel, padded.end().0);
    }

    #[allow(clippy::too_many_lines)] // 文言の引数を改行して書く分だけ長い
    fn apply_final(&mut self, event: &AsrEvent) -> Vec<CoreEvent> {
        if self.current_job().is_none() {
            return Vec::new();
        }
        if let Some(rerecognition) = &mut self.recognition.rerecognition {
            rerecognition.finals.push(event.clone());
            return Vec::new();
        }
        if self.recognition.text.speaker.is_running() {
            let label = event.speaker.as_deref();
            let label = self
                .allowed_speaker(label, event.speaker_status.as_deref())
                .map(str::to_owned);
            let checks = &mut self.recognition.text.speaker;
            checks.keep_final(event, label.as_deref());
            return Vec::new();
        }
        if self.recognition.text.keep_final(event) {
            return Vec::new();
        }
        let Some((rate, total)) = self.timeline() else {
            return Vec::new();
        };
        let body: String = event
            .text
            .chars()
            .filter(|c| !text::is_line_break(*c))
            .collect();
        let body = body.trim();
        let mut events = self.clear_channel_partial(event.channel);
        if body.is_empty() || total == 0 {
            return events;
        }

        let lane_end = self.recognition.lane_end(event.channel);
        let Some((padded, range, precision)) = final_ranges(event, (rate, total), lane_end) else {
            // 同じチャンネルの前の発話と完全に重なる・音声の外: 時間を決められない Segment は作らない。
            events.push(CoreEvent::Notice {
                level: NoticeLevel::Warning,
                code: "asrFinalNoTime".into(),
                message: tr!("appRecognition.applyFinal").into(),
            });
            return events;
        };
        let label = self.allowed_speaker(event.speaker.as_deref(), event.speaker_status.as_deref());
        let speaker = self.speaker_for(label, event.speaker_name.as_deref());
        let chars = final_chars(event, body, (rate, 0, total), speaker);

        let document = self.document().clone();
        let mut chunks = document.chunks().to_vec();
        // 利用者が先の方に作った Chunk は避けて、その間に作る。
        let known = document.chunks().len() - chunks_ahead(&document, padded.start());
        let (known, ahead) = document.chunks().split_at(known);
        let added = new_chunks(known, padded, range);
        for range in added.into_iter().flat_map(|r| outside(r, ahead)) {
            let id = self.ids.new_id(&|id| {
                document.is_id_taken(id) || chunks.iter().any(|c| c.id == ChunkId(id))
            });
            chunks.push(Chunk {
                id: ChunkId(id),
                range,
            });
        }
        let segment_id =
            SegmentId(self.ids.new_id(&|id| {
                document.is_id_taken(id) || chunks.iter().any(|c| c.id == ChunkId(id))
            }));
        let segment =
            match Segment::new(segment_id, range, chars, precision, event.language.clone()) {
                Ok(s) => s,
                Err(e) => {
                    events.push(CoreEvent::Notice {
                        level: NoticeLevel::Warning,
                        code: "asrFinalRejected".into(),
                        message: tr!("appRecognition.applyFinal2", message = e.message),
                    });
                    return events;
                }
            };
        let mut segments = document.segments().to_vec();
        segments.insert(self.final_position(event.channel, range), Arc::new(segment));
        match document.with_parts(chunks, segments, document.lineage().to_vec()) {
            Ok(next) => {
                self.text_stage.record_final(event, segment_id, body);
                self.record_spoken(event, segment_id, padded);
                events.extend(self.commit_external(next));
                events.push(CoreEvent::FinalCommitted {
                    doc_revision: self.revision(),
                    segment_ids: vec![Id16(segment_id.to_string())],
                });
                // ライブラリが発話の先頭を持てなかった（負荷が高すぎたなど。通常は起きない）。
                if event.lost_head_sec >= LOST_HEAD_NOTICE_SEC {
                    events.push(CoreEvent::Notice {
                        level: NoticeLevel::Warning,
                        code: "asrLostHead".into(),
                        message: tr!(
                            "appRecognition.applyFinal3",
                            lost_head_sec = format_args!("{:.1}", event.lost_head_sec),
                            speech_t0 = format_args!("{:.0}", event.speech_t0)
                        ),
                    });
                }
            }
            Err(e) => events.push(CoreEvent::Notice {
                level: NoticeLevel::Warning,
                code: "asrFinalRejected".into(),
                message: tr!("appRecognition.applyFinal2", message = e.message),
            }),
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_map_to_samples_within_the_audio() {
        assert_eq!(to_sample(1.5, 16_000, 100_000), 24_000);
        assert_eq!(to_sample(-0.2, 16_000, 100_000), 0);
        assert_eq!(to_sample(f64::NAN, 16_000, 100_000), 0);
        assert_eq!(to_sample(99.0, 16_000, 100_000), 100_000);
    }

    #[test]
    fn times_follow_raw_text_and_changed_chars_get_none() {
        // 表示「うん。今月1日。」 / raw「うん今月一日」
        let graphemes = text::graphemes("うん。今月1日。");
        let raw: Vec<char> = "うん今月一日".chars().collect();
        let times = vec![10, 20, 30, 40, 50, 60];
        assert_eq!(
            align(&graphemes, &raw, &times),
            vec![
                Some(10),
                Some(20),
                None,
                Some(30),
                Some(40),
                None,
                Some(60),
                None
            ]
        );
    }

    /// ビットレートが途中で下がる、長さの書かれていない MP3（中身は無音）。symphonia の推定は短すぎる。
    fn vbr_mp3_without_length() -> (std::path::PathBuf, u64) {
        // 44.1 kHz モノラルのフレーム: 320 kbps（索引 14）と 32 kbps（索引 1）。
        let frame = |index: u8, kbps: usize| {
            let mut bytes = vec![0u8; 144_000 * kbps / 44_100];
            bytes[..4].copy_from_slice(&[0xFF, 0xFB, index << 4, 0xC0]);
            bytes
        };
        let mut bytes = frame(14, 320).repeat(20);
        bytes.extend(frame(1, 32).repeat(200));
        let path = std::env::temp_dir().join(format!("app-core-vbr-{}.mp3", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        (path, 220 * 1152)
    }

    /// 以前の版が推定した長さで保存した文書も開け、末尾まで扱える。
    #[test]
    fn a_recorded_length_that_was_an_estimate_still_opens_with_the_whole_audio() {
        let (path, frames) = vbr_mp3_without_length();
        let open = |recorded| AudioTrack::open_recorded(AudioSource::file(&path), recorded);
        assert_eq!(
            AudioTrack::open(&path.to_string_lossy()).unwrap().frames,
            frames
        );
        assert_eq!(open(frames / 2).unwrap().unwrap().frames, frames);
        // 記録済みの区間が音声の外に出ないよう、長い記録は縮めない。
        assert_eq!(open(frames + 10).unwrap().unwrap().frames, frames + 10);
        let _ = std::fs::remove_file(&path);
    }

    /// 長さの書かれた音声が記録と違うなら、同じ音声ではない。
    #[test]
    fn a_different_length_of_a_measured_audio_is_not_accepted() {
        let path = std::env::temp_dir().join(format!("app-core-len-{}.jrn", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let format = audio::JournalFormat {
            sample_rate: 16_000,
            channels: 1,
        };
        let mut writer = audio::JournalWriter::create(&path, format, 0).unwrap();
        writer.append(&[0.1; 160]);
        writer.finish().unwrap();
        let open = |recorded| AudioTrack::open_recorded(AudioSource::file(&path), recorded);
        assert!(open(160).unwrap().is_some());
        assert!(open(161).unwrap().is_none());
        let _ = std::fs::remove_file(&path);
    }

    /// 長い数字の書き換えの後ろの文字も時刻を失わない。
    #[test]
    fn times_survive_a_long_rewrite_before_them() {
        let raw: Vec<char> = "二千二十五年三月".chars().collect();
        let times: Vec<u64> = (1..=8).map(|n| n * 10).collect();
        let aligned = align(&text::graphemes("2025年3月"), &raw, &times);
        assert_eq!(aligned, [None, None, None, None, Some(60), None, Some(80)]);
    }

    #[test]
    fn alignment_without_times_is_all_none() {
        let graphemes = text::graphemes("はい");
        assert_eq!(align(&graphemes, &[], &[]), vec![None, None]);
    }
}
