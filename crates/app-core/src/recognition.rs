//! 認識結果の文書への反映（ロードマップ P3）。
//!
//! - ASR は [`Recognizer`] の背後に置く（製品は `asr_adapter::LiveEngine`、試験は Mock）。
//!   ネイティブの型は Adapter の外へ出ず、ここでは写し取った [`AsrEvent`] だけを扱う。
//! - Final は届いた順に Chunk と Segment として文書の末尾へ加える（Undo の対象にしない）。
//!   Chunk はパディング込みの区間、Segment は発話そのものの区間（asr-performance-plan §4.4）。
//! - 文字時刻は `raw_text` の文字ごとに届く。表示本文の書記素と一致する文字だけに付け、
//!   句読点・正規化で変わった文字は時刻なしにする（比例配分しない。基本仕様 §16.34.6）。
//! - Job を取り消した後に届いたイベントは反映しない（世代の無効化）。

use audio::AudioSource;
use std::sync::Arc;

use asr_adapter::{AsrEvent, Delivery, EventKind, FeedStats};
use contract::{
    AudioInfo, CommandResult, CoreEvent, Id16, NoticeLevel, PartialView, RejectCode, SamplePos,
};
use domain::{
    CharAlignment, Chunk, ChunkId, Generation, JobId, SampleRange, SampleRate, Segment, SegmentId,
    SpeakerId, TimePrecision, TranscriptChar, TranscriptDocument, text,
};

use crate::core::{Core, SpeakerEntry};

/// これ以上欠けたら知らせる（秒）。
const LOST_HEAD_NOTICE_SEC: f64 = 0.05;

/// 認識器（ライブエンジン）。操作はすべて待たずに戻るか、短時間で戻ること。
pub trait Recognizer: Send + Sync {
    /// 新しい会議として時間軸を 0 から始める（以前のイベントは届かなくなる）。
    fn new_session(&self) -> Result<(), String>;
    /// [`Self::new_session`] と同じだが、以後のイベントの時刻は `seconds` から始まる
    /// （止めた文字起こしの続きで、音声の途中から渡すとき）。
    fn new_session_at(&self, seconds: f64) -> Result<(), String> {
        if seconds > 0.0 {
            return Err("この認識器は音声の途中からの認識に対応していません。".into());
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
    /// 多チャンネルの音声を [`Self::feed_channels`] で分けたまま渡すべきか（認識モードが mix 以外）。
    fn keeps_channels(&self) -> bool {
        false
    }
    /// 直近の認識でライブラリが選んだ入力の扱い（`input_mode_used`）。確定を待った後に呼ぶ。
    fn input_mode_used(&self) -> Option<String> {
        None
    }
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
    /// ホットワードを置き換える（次の確定から効く）。モデルが書けず使われない語を返す。
    /// エンジンの準備が終わるまで待つことがあるので、アクターのスレッドからは呼ばない。
    fn set_hotwords(&self, terms: &[String]) -> Result<Vec<String>, String> {
        let _ = terms;
        Err("この認識器はホットワードに対応していません。".into())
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
        Err("この認識器は声紋のバックアップに対応していません。".into())
    }
    /// パスフレーズで封印した声紋を取り込み、声紋ストアへ書く（置き換え）。
    fn import_voiceprints(&self, path: &std::path::Path, passphrase: &str) -> Result<(), String> {
        let _ = (path, passphrase);
        Err("この認識器は声紋のバックアップに対応していません。".into())
    }
}

/// 音声ファイルの読み出しを 16 kHz へ変換して認識器へ渡す。認識器がチャンネルを分けて
/// 扱えて、2 チャンネル以上なら分けたまま、そうでなければ mono に混ぜて渡す。
pub(crate) struct FileFeeder(audio::Converter);

impl FileFeeder {
    pub(crate) fn new(
        recognizer: &dyn Recognizer,
        rate: u32,
        channels: u16,
    ) -> Result<Self, String> {
        audio::Converter::new(rate, channels, recognizer.keeps_channels())
            .map(Self)
            .map_err(|e| e.to_string())
    }

    /// `raw`（インターリーブ）を変換して渡す。
    pub(crate) fn feed(&mut self, recognizer: &dyn Recognizer, raw: &[f32]) -> Result<(), String> {
        let mut pcm = Vec::new();
        self.0.process(raw, &mut pcm).map_err(|e| e.to_string())?;
        self.deliver(recognizer, pcm)
    }

    /// 残りを出し切って渡す。
    pub(crate) fn finish(&mut self, recognizer: &dyn Recognizer) -> Result<(), String> {
        let mut pcm = Vec::new();
        self.0.finish(&mut pcm).map_err(|e| e.to_string())?;
        self.deliver(recognizer, pcm)
    }

    fn deliver(&self, recognizer: &dyn Recognizer, pcm: Vec<f32>) -> Result<(), String> {
        match self.0.output_channels() {
            _ if pcm.is_empty() => Ok(()),
            1 => recognizer.feed(pcm),
            channels => recognizer.feed_channels(pcm, channels),
        }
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

    fn keeps_channels(&self) -> bool {
        asr_adapter::LiveEngine::keeps_channels(self)
    }

    fn input_mode_used(&self) -> Option<String> {
        let stats = self.call(|engine| engine.stats()).ok()?;
        stats.get("input_mode_used")?.as_str().map(str::to_owned)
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
    /// 認識の入力（16 kHz mono）をメモリに持つ場合。無ければ `source` から読む。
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

    /// 任意の形式の PCM（インターリーブ）から作る。認識の入力は 16 kHz mono へ変換する。
    pub fn from_pcm(
        path: impl Into<String>,
        sample_rate: u32,
        channels: u16,
        interleaved: &[f32],
    ) -> Result<Self, String> {
        let asr =
            audio::to_target_rate(interleaved, sample_rate, channels).map_err(|e| e.to_string())?;
        Ok(Self {
            source: AudioSource::file(path.into()),
            sample_rate,
            channels,
            frames: (interleaved.len() / usize::from(channels)) as u64,
            asr_samples: Some(asr.into()),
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
    pub job: Option<ActiveJob>,
    generation: Generation,
    /// ライブラリの話者ID（`spk_0` 等）→ 文書の話者。
    pub(crate) speakers: Vec<(String, SpeakerId)>,
    /// `speakers` のうち、そのセッションでしか通じない話者ID（声紋で識別した話者は含まない）。
    session_labels: Vec<String>,
    /// 実行中の Job が音声ファイル全体の文字起こし（録音中の認識・再認識ではない）か。
    whole_file: bool,
    partial_shown: bool,
    /// 実行中の Job が再認識なら、その計画と届いた Final（完了まで文書へ反映しない）。
    pub(crate) rerecognition: Option<crate::rerecognition::ReRecognition>,
}

impl RecognitionState {
    /// ライブラリの話者ID との対応を忘れる（別の文書になった）。
    pub(crate) fn clear_speaker_map(&mut self) {
        self.speakers.clear();
        self.session_labels.clear();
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
            engine: EngineAvailability::Unavailable("ASRライブラリが設定されていません。".into()),
            audio: None,
            job: None,
            generation: Generation::INITIAL,
            speakers: Vec::new(),
            session_labels: Vec::new(),
            whole_file: false,
            partial_shown: false,
            rerecognition: None,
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
    Continued {
        seconds: f64,
        rest: Box<RecognitionInput>,
    },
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
/// 同じ文字が近く（先読み3文字以内）にあればその時刻を使い、なければ時刻なし。
fn align(graphemes: &[&str], raw: &[char], times: &[u64]) -> Vec<Option<u64>> {
    const LOOKAHEAD: usize = 3;
    let mut next = 0;
    graphemes
        .iter()
        .map(|g| {
            let mut chars = g.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return None;
            };
            let end = (next + LOOKAHEAD).min(raw.len());
            let found = (next..end).find(|&k| raw[k] == c)?;
            next = found + 1;
            times.get(found).copied()
        })
        .collect()
}

/// Final の Chunk の区間（パディング込み）。前の Chunk と重なる分は除く。残らなければ `None`。
fn chunk_range(
    event: &AsrEvent,
    (rate, total): (u32, u64),
    previous_end: u64,
) -> Option<SampleRange> {
    let start = to_sample(event.t0, rate, total).max(previous_end);
    let end = to_sample(event.t1, rate, total).max(to_sample(event.speech_t1, rate, total));
    SampleRange::new(start, end)
}

impl Core {
    /// 保存済みの本文から、反映済みの Final が作った Segment を探し、話者 ID と文の段の対応を戻す。
    /// `from` は探し始める Chunk で、見つけた次の位置へ進める。話者 ID が決まらなければ `false`。
    ///
    /// Final は届いた順に 1 つずつ Chunk を作り、終わりの位置は前の Chunk に左右されない。
    pub(crate) fn restore_applied_final(&mut self, event: &AsrEvent, from: &mut usize) -> bool {
        let label = self.allowed_speaker(event.speaker.as_deref(), event.speaker_status.as_deref());
        let document = self.document();
        let found = self.timeline().and_then(|timeline| {
            let expected = chunk_range(event, timeline, 0)?;
            let offset = document.chunks().get(*from..)?.iter().position(|c| {
                c.range.end() == expected.end() && c.range.start() >= expected.start()
            })?;
            let range = document.chunks()[*from + offset].range;
            let segment = document
                .segments()
                .iter()
                .find(|s| s.range().start() >= range.start() && s.range().end() <= range.end())?;
            Some((*from + offset + 1, Arc::clone(segment)))
        });
        let Some((next, segment)) = found else {
            return label.is_none();
        };
        *from = next;
        self.text_stage
            .record_final(event, segment.id(), segment.text());
        let Some(label) = label else {
            return true;
        };
        if self.recognition.speakers.iter().any(|(l, _)| l == label) {
            return true;
        }
        let Some(speaker) = segment.chars().iter().find_map(|c| c.speaker) else {
            return false;
        };
        self.recognition.speakers.push((label.to_owned(), speaker));
        if event.speaker_name.is_none() {
            self.recognition.session_labels.push(label.to_owned());
        }
        true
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
                    "音声のサンプルレートが不正です。",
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
                    format!("音声認識を使えません: {reason}"),
                ));
            }
            EngineAvailability::Preparing | EngineAvailability::Ready => {}
        }
        if self.recognition.job.is_some() || self.recording.is_some() {
            return Err(CommandResult::rejected(
                RejectCode::Locked,
                "録音中・認識中です。",
            ));
        }
        let Some(audio) = &self.recognition.audio else {
            return Err(CommandResult::rejected(
                RejectCode::NoTargetSegment,
                "認識する音声がありません。先に音声を取り込んでください。",
            ));
        };
        let input = if self.document().segments().is_empty() {
            audio.asr_samples.clone().map_or_else(
                || RecognitionInput::File(audio.source.clone()),
                RecognitionInput::Samples,
            )
        } else if let Some(from) = self.resume_position() {
            Self::rest_of_audio(audio, from)
        } else {
            // 認識済みの区間をやり直すのは Chunk 単位の再認識（P3-02）で行う。
            return Err(CommandResult::rejected(
                RejectCode::Locked,
                "この音声は認識済みです。やり直す区間を選んで再認識してください。",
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
    pub(crate) fn resume_position(&self) -> Option<u64> {
        if self.recognition.job.is_some()
            || self.recording.is_some()
            || self.document().segments().is_empty()
        {
            return None;
        }
        let frames = self.recognition.audio.as_ref()?.frames;
        let from = self.document().chunks().last()?.range.end().0;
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
    fn rest_of_audio(audio: &AudioTrack, from: u64) -> RecognitionInput {
        // メモリ上の 16 kHz mono は原本と同じ時間軸。
        let samples = audio.asr_samples.as_ref().and_then(|samples| {
            let rest = samples.get(usize::try_from(from).ok()?..)?;
            Some(RecognitionInput::Samples(rest.into()))
        });
        let rest = samples.unwrap_or_else(|| RecognitionInput::FileRange {
            source: audio.source.clone(),
            start: from,
            end: audio.frames,
        });
        #[allow(clippy::cast_precision_loss)]
        let seconds = from as f64 / f64::from(audio.sample_rate);
        RecognitionInput::Continued {
            seconds,
            rest: Box::new(rest),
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
                    "対象の処理は実行中ではありません。",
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
            return self.finish_rerecognition(error);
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
                    "文字起こしを停止しました。もう一度始めると、最初から文字起こしします。"
                } else {
                    "文字起こしを停止しました。ここまでの文字は残ります。もう一度始めると、続きから文字起こしします。"
                }
                .into(),
            });
        }
        if let Some(message) = error {
            events.push(CoreEvent::Notice {
                level: NoticeLevel::Error,
                code: "asrFailed".into(),
                message: format!("音声認識が失敗しました: {message}"),
            });
        }
        events
    }

    /// Adapter から届いたものを反映する。
    pub fn apply_delivery(&mut self, delivery: Delivery) -> Vec<CoreEvent> {
        match delivery {
            Delivery::Ready(info) => {
                self.recognition.engine = EngineAvailability::Ready;
                let mut events = vec![self.status_event()];
                if !info.init_warnings.is_empty() {
                    events.push(CoreEvent::Notice {
                        level: NoticeLevel::Warning,
                        code: "asrInitWarnings".into(),
                        message: format!(
                            "音声認識の一部の機能が無効です: {}",
                            info.init_warnings.join("; ")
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
            // 話者の振り直しは後続で反映する。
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
                format!(
                    "約 {seconds:.1} 秒分の音声を認識に渡せませんでした（{reason}）。その区間は文字になっていません。範囲を指定して再認識してください。"
                )
            } else {
                format!(
                    "約 {seconds:.1} 秒分の音声を認識に渡せませんでした（{reason}）。音声は録音されています。録音の後でその区間を自動で再認識します。"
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
        if self.recognition.rerecognition.is_some() {
            return Vec::new();
        }
        // 空の Partial は「途中結果なし」（発話の確定直後など）。
        if event.text.trim().is_empty() {
            return self.clear_partial();
        }
        self.recognition.partial_shown = true;
        vec![CoreEvent::PartialUpdated {
            partial: PartialView {
                job_id: Id16(job.id.to_string()),
                generation: job.generation.0,
                anchor_after_segment_id: self
                    .document()
                    .segments()
                    .last()
                    .map(|s| Id16(s.id().to_string())),
                text: event.text.clone(),
            },
        }]
    }

    fn clear_partial(&mut self) -> Vec<CoreEvent> {
        match self.recognition.job {
            Some(job) if std::mem::take(&mut self.recognition.partial_shown) => {
                vec![CoreEvent::PartialCleared {
                    job_id: Id16(job.id.to_string()),
                }]
            }
            _ => Vec::new(),
        }
    }

    fn speaker_for(&mut self, label: Option<&str>, name: Option<&str>) -> Option<SpeakerId> {
        let label = label?;
        if let Some((_, id)) = self.recognition.speakers.iter().find(|(l, _)| l == label) {
            return Some(*id);
        }
        let taken: Vec<SpeakerId> = self.speakers().iter().map(|s| s.id).collect();
        let id = SpeakerId(self.ids.new_id(&|id| taken.iter().any(|t| t.0 == id)));
        // 続きから始めたときは、止める前の話者と同じ名前にしない。
        let mut number = self.recognition.speakers.len() + 1;
        while self
            .speakers()
            .iter()
            .any(|s| s.name == format!("話者{number}"))
        {
            number += 1;
        }
        self.recognition.speakers.push((label.to_owned(), id));
        if name.is_none() {
            self.recognition.session_labels.push(label.to_owned());
        }
        self.add_speaker(SpeakerEntry {
            id,
            name: name.map_or_else(|| format!("話者{number}"), str::to_owned),
            role: None,
        });
        Some(id)
    }

    fn apply_final(&mut self, event: &AsrEvent) -> Vec<CoreEvent> {
        if self.current_job().is_none() {
            return Vec::new();
        }
        if let Some(rerecognition) = &mut self.recognition.rerecognition {
            rerecognition.finals.push(event.clone());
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
        let mut events = self.clear_partial();
        if body.is_empty() || total == 0 {
            return events;
        }

        // Chunk: パディング込みの区間。前の Chunk と重ならないようにする。
        let document = self.document();
        let previous_end = document.chunks().last().map_or(0, |c| c.range.end().0);
        let Some(chunk_range) = chunk_range(event, (rate, total), previous_end) else {
            // 前の発話と完全に重なる・音声の外: 時間を決められない Segment は作らない。
            events.push(CoreEvent::Notice {
                level: NoticeLevel::Warning,
                code: "asrFinalNoTime".into(),
                message: "時間範囲を決められない認識結果を反映しませんでした。".into(),
            });
            return events;
        };
        // Segment: 発話そのものの区間（Chunk の内側）。決められなければ Chunk の区間で代替する。
        let clamp = |s: u64| s.clamp(chunk_range.start().0, chunk_range.end().0);
        let (range, precision) = match SampleRange::new(
            clamp(to_sample(event.speech_t0, rate, total)),
            clamp(to_sample(event.speech_t1, rate, total)),
        ) {
            Some(r) => (r, TimePrecision::Segment),
            None => (chunk_range, TimePrecision::ChunkFallback),
        };

        let label = self.allowed_speaker(event.speaker.as_deref(), event.speaker_status.as_deref());
        let speaker = self.speaker_for(label, event.speaker_name.as_deref());
        let chars = final_chars(event, body, (rate, 0, total), speaker);

        let document = self.document().clone();
        let chunk_id = ChunkId(self.ids.new_id(&|id| document.is_id_taken(id)));
        let segment_id = SegmentId(
            self.ids
                .new_id(&|id| document.is_id_taken(id) || id == chunk_id.0),
        );
        let segment =
            match Segment::new(segment_id, range, chars, precision, event.language.clone()) {
                Ok(s) => s,
                Err(e) => {
                    events.push(CoreEvent::Notice {
                        level: NoticeLevel::Warning,
                        code: "asrFinalRejected".into(),
                        message: format!("認識結果を反映できませんでした: {}", e.message),
                    });
                    return events;
                }
            };
        let mut chunks = document.chunks().to_vec();
        chunks.push(Chunk {
            id: chunk_id,
            range: chunk_range,
        });
        let mut segments = document.segments().to_vec();
        segments.push(Arc::new(segment));
        match document.with_parts(chunks, segments, document.lineage().to_vec()) {
            Ok(next) => {
                self.text_stage.record_final(event, segment_id, body);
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
                        message: format!(
                            "発話の始めの {:.1} 秒を文字にできませんでした（{:.0} 秒付近）。必要なら範囲を指定して再認識してください。",
                            event.lost_head_sec, event.speech_t0
                        ),
                    });
                }
            }
            Err(e) => events.push(CoreEvent::Notice {
                level: NoticeLevel::Warning,
                code: "asrFinalRejected".into(),
                message: format!("認識結果を反映できませんでした: {}", e.message),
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

    #[test]
    fn alignment_without_times_is_all_none() {
        let graphemes = text::graphemes("はい");
        assert_eq!(align(&graphemes, &[], &[]), vec![None, None]);
    }
}

#[cfg(test)]
mod feeder_tests {
    use super::{FileFeeder, Recognizer, mix_down};
    use std::sync::Mutex;

    /// 渡された（チャンネル数, 値の数）を記録する。
    struct Seen {
        keeps: bool,
        calls: Mutex<Vec<(u16, usize)>>,
    }

    impl Recognizer for Seen {
        fn new_session(&self) -> Result<(), String> {
            Ok(())
        }
        fn feed(&self, samples: Vec<f32>) -> Result<(), String> {
            self.calls.lock().unwrap().push((1, samples.len()));
            Ok(())
        }
        fn feed_channels(&self, interleaved: Vec<f32>, channels: u16) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push((channels, interleaved.len()));
            Ok(())
        }
        fn keeps_channels(&self) -> bool {
            self.keeps
        }
        fn finish(&self) -> Result<(), String> {
            Ok(())
        }
        fn cancel(&self) -> Result<(), String> {
            Ok(())
        }
    }

    fn fed(keeps: bool, channels: u16) -> Vec<(u16, usize)> {
        let seen = Seen {
            keeps,
            calls: Mutex::new(Vec::new()),
        };
        let mut feeder = FileFeeder::new(&seen, 16_000, channels).unwrap();
        let raw = vec![0.1f32; 1_600 * usize::from(channels)];
        feeder.feed(&seen, &raw).unwrap();
        feeder.finish(&seen).unwrap();
        seen.calls.into_inner().unwrap()
    }

    #[test]
    fn チャンネルを分ける認識器には多チャンネルのまま渡す() {
        assert_eq!(fed(true, 2), vec![(2, 3_200)]);
        // mix の認識器・1 チャンネルの音声は今まで通り mono。
        assert_eq!(fed(false, 2), vec![(1, 1_600)]);
        assert_eq!(fed(true, 1), vec![(1, 1_600)]);
    }

    #[test]
    fn 既定の多チャンネル供給は平均して_mono_にする() {
        assert_eq!(mix_down(&[0.2, 0.4, 1.0, 0.0], 2), vec![0.3, 0.5]);
    }
}
