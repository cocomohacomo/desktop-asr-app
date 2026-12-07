//! 再生スレッド: [`Renderer`] で描画し、出力（デバイス）へ少し先まで送り込む。
//!
//! 出力側が実際に鳴らしたフレーム数から、元の音声の再生位置を求めて知らせる。
//! 再生対象の切り替え・シーク・停止では、出力に溜まった音声を捨ててから新しい音声を送る
//! （古い音声が鳴り続けない）。速度の変更は溜まっている分（約 0.1 秒）の後に効く。
//! 音量は出力側で掛けるので即時に効く。

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::AudioError;
use crate::playback::{PlayRange, Renderer};
use crate::reader::AudioReader;

/// 一度に描画する長さ（出力フレーム）。出力の空きがこれ以上あるときに描画する。
const CHUNK_MS: u32 = 10;
/// 位置を知らせる間隔。
const REPORT_EVERY: Duration = Duration::from_millis(50);

/// 再生の出力先。製品は cpal の出力ストリーム、試験は擬似デバイス。
pub trait OutputSink: Send {
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> u16;
    /// 今すぐ送れるフレーム数。
    fn free_frames(&self) -> usize;
    /// インターリーブの音声を送る（`free_frames` 以内）。
    fn push(&mut self, samples: &[f32]);
    /// 送ったがまだ鳴っていない音声を捨てる。戻った後は古い音声を鳴らさない。
    fn flush(&mut self);
    /// これまでに鳴らしたフレーム数（単調増加）。
    fn played_frames(&self) -> u64;
    fn set_volume(&mut self, volume: f32);
    /// デバイスを使えなくなった理由。
    fn failure(&self) -> Option<String> {
        None
    }
}

/// 再生スレッドからの知らせ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerReport {
    /// 元の音声で今鳴っている位置。
    Position(u64),
    /// ループしない範囲の終わりまで鳴らし終えた。
    Ended,
    /// 再生できなくなった（読み込み失敗・デバイスの喪失）。再生は止まる。
    Failed(String),
}

enum Control {
    Play(Box<dyn AudioReader>, PlayRange),
    SetRange(PlayRange, bool),
    Seek(u64),
    Speed(f32),
    Volume(f32),
    Stop,
}

/// 再生器。操作は待たずに戻り、結果は `on_report` で届く。破棄すると止まる。
pub struct Player {
    control: Option<Sender<Control>>,
    worker: Option<JoinHandle<()>>,
    format: (u32, u16),
}

impl std::fmt::Debug for Player {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Player")
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

impl Player {
    /// 出力先を受け取って再生スレッドを起動する。
    pub fn start(
        sink: Box<dyn OutputSink>,
        on_report: Box<dyn FnMut(PlayerReport) + Send>,
    ) -> Result<Self, AudioError> {
        let format = (sink.sample_rate(), sink.channels());
        let (tx, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("playback".into())
            .spawn(move || Worker::new(sink, on_report).run(&rx))
            .map_err(|e| AudioError::Device(format!("再生スレッドを起動できません: {e}")))?;
        Ok(Self {
            control: Some(tx),
            worker: Some(worker),
            format,
        })
    }

    /// 出力のサンプルレートとチャンネル数。
    pub fn output_format(&self) -> (u32, u16) {
        self.format
    }

    /// 音声と範囲を指定して、範囲の先頭から鳴らす。
    pub fn play(&self, reader: Box<dyn AudioReader>, range: PlayRange) {
        self.send(Control::Play(reader, range));
    }

    /// 範囲を変える。`restart` なら先頭から、そうでなければ今の位置が範囲内なら続ける。
    pub fn set_range(&self, range: PlayRange, restart: bool) {
        self.send(Control::SetRange(range, restart));
    }

    pub fn seek(&self, position: u64) {
        self.send(Control::Seek(position));
    }

    pub fn set_speed(&self, speed: f32) {
        self.send(Control::Speed(speed));
    }

    pub fn set_volume(&self, volume: f32) {
        self.send(Control::Volume(volume));
    }

    pub fn stop(&self) {
        self.send(Control::Stop);
    }

    fn send(&self, control: Control) {
        if let Some(tx) = &self.control {
            let _ = tx.send(control);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.control.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Worker {
    sink: Box<dyn OutputSink>,
    on_report: Box<dyn FnMut(PlayerReport) + Send>,
    renderer: Option<Renderer>,
    playing: bool,
    speed: f32,
    /// 出力へ送ったフレーム数（`played_frames` と同じ数え方）。
    pushed: u64,
    /// (出力のフレーム番号, 元の位置, 元の進み/出力1フレーム)。描画の区切りごと。
    marks: VecDeque<(u64, u64, f64)>,
    /// 範囲の終わりまで描画し、鳴り終わるのを待っている。
    draining: bool,
    last_report: Instant,
    last_position: Option<u64>,
    buffer: Vec<f32>,
}

impl Worker {
    fn new(sink: Box<dyn OutputSink>, on_report: Box<dyn FnMut(PlayerReport) + Send>) -> Self {
        let pushed = sink.played_frames();
        Self {
            sink,
            on_report,
            renderer: None,
            playing: false,
            speed: 1.0,
            pushed,
            marks: VecDeque::new(),
            draining: false,
            last_report: Instant::now(),
            last_position: None,
            buffer: Vec::new(),
        }
    }

    fn run(mut self, rx: &Receiver<Control>) {
        loop {
            let control = if self.playing || self.draining {
                match rx.recv_timeout(Duration::from_millis(5)) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            } else {
                match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => break,
                }
            };
            if let Some(control) = control {
                self.apply(control);
                // 溜まった操作はまとめて反映する。
                while let Ok(control) = rx.try_recv() {
                    self.apply(control);
                }
            }
            if let Some(message) = self.sink.failure() {
                self.halt();
                (self.on_report)(PlayerReport::Failed(message));
                // 出力を失ったので、以後は操作を受けても鳴らさない。
                while rx.recv().is_ok() {}
                break;
            }
            if self.playing {
                self.fill();
            }
            self.report();
        }
        self.sink.flush();
    }

    fn apply(&mut self, control: Control) {
        match control {
            Control::Play(reader, range) => {
                self.restart_output();
                let (rate, channels) = (self.sink.sample_rate(), self.sink.channels());
                match Renderer::new(reader, rate, channels, range) {
                    Ok(mut renderer) => {
                        renderer.set_speed(self.speed);
                        self.renderer = Some(renderer);
                        self.playing = true;
                        self.last_position = None;
                    }
                    Err(e) => {
                        self.halt();
                        (self.on_report)(PlayerReport::Failed(e.to_string()));
                    }
                }
            }
            Control::SetRange(range, restart) => {
                if let Some(renderer) = &mut self.renderer {
                    let before = renderer.position();
                    let was = renderer.range();
                    renderer.set_range(range, restart);
                    // 位置が飛んだときだけ、溜まった音声を捨てる。
                    if renderer.position() != before || (was.looping && !range.looping) {
                        let position = renderer.position();
                        self.restart_output();
                        if let Some(renderer) = &mut self.renderer {
                            renderer.seek(position);
                        }
                    }
                    self.playing = true;
                }
            }
            Control::Seek(position) => {
                if self.renderer.is_some() {
                    self.restart_output();
                    if let Some(renderer) = &mut self.renderer {
                        renderer.seek(position);
                    }
                    self.playing = true;
                }
            }
            Control::Speed(speed) => {
                self.speed = speed;
                if let Some(renderer) = &mut self.renderer {
                    renderer.set_speed(speed);
                }
            }
            Control::Volume(volume) => self.sink.set_volume(volume.clamp(0.0, 1.0)),
            Control::Stop => self.halt(),
        }
    }

    /// 溜まった音声を捨て、描画を出力の現在位置から始め直す。
    fn restart_output(&mut self) {
        // 捨てる前の位置から描画をやり直す（シーク等は呼び出し側で上書きする）。
        let resume = self.current_position();
        self.sink.flush();
        self.pushed = self.sink.played_frames();
        self.marks.clear();
        self.draining = false;
        if let (Some(renderer), Some(position)) = (&mut self.renderer, resume) {
            renderer.seek(position);
        }
    }

    fn halt(&mut self) {
        self.sink.flush();
        self.pushed = self.sink.played_frames();
        self.marks.clear();
        self.renderer = None;
        self.playing = false;
        self.draining = false;
    }

    fn fill(&mut self) {
        let channels = usize::from(self.sink.channels());
        let chunk = (self.sink.sample_rate() * CHUNK_MS / 1000).max(1) as usize;
        while self.sink.free_frames() >= chunk {
            let Some(renderer) = &mut self.renderer else {
                return;
            };
            self.buffer.clear();
            let step = renderer.step();
            let piece = match renderer.render(chunk, &mut self.buffer) {
                Ok(piece) => piece,
                Err(e) => {
                    self.halt();
                    (self.on_report)(PlayerReport::Failed(e.to_string()));
                    return;
                }
            };
            if piece.frames > 0 {
                self.marks
                    .push_back((self.pushed, piece.source_start, step));
                self.sink.push(&self.buffer[..piece.frames * channels]);
                self.pushed += piece.frames as u64;
            }
            if piece.ended {
                self.playing = false;
                self.draining = true;
                return;
            }
        }
    }

    /// 今鳴っている元の位置。
    fn current_position(&mut self) -> Option<u64> {
        let played = self.sink.played_frames();
        while self.marks.len() > 1 && self.marks[1].0 <= played {
            self.marks.pop_front();
        }
        let &(at, source, step) = self.marks.front()?;
        let ahead = played
            .saturating_sub(at)
            .min(self.pushed.saturating_sub(at));
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss
        )]
        let offset = (ahead as f64 * step) as u64;
        let position = source + offset;
        Some(match self.renderer.as_ref().map(Renderer::range) {
            // ループで先頭へ戻った直後は、範囲内へ折り返す。
            Some(range) if range.looping && range.end > range.start && position >= range.end => {
                range.start + (position - range.start) % (range.end - range.start)
            }
            _ => position,
        })
    }

    fn report(&mut self) {
        if self.draining && self.sink.played_frames() >= self.pushed {
            self.draining = false;
            self.marks.clear();
            self.renderer = None;
            (self.on_report)(PlayerReport::Ended);
            return;
        }
        if !(self.playing || self.draining) || self.last_report.elapsed() < REPORT_EVERY {
            return;
        }
        self.last_report = Instant::now();
        if let Some(position) = self.current_position()
            && self.last_position != Some(position)
        {
            self.last_position = Some(position);
            (self.on_report)(PlayerReport::Position(position));
        }
    }
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;

    /// 実時間で鳴らす擬似デバイス（1 ms ごとに rate/1000 フレーム消費する別スレッド）。
    #[derive(Clone)]
    struct FakeSink {
        state: Arc<Mutex<FakeState>>,
        played: Arc<AtomicU64>,
    }

    struct FakeState {
        queue: VecDeque<f32>,
        heard: Vec<f32>,
        volume: f32,
    }

    impl FakeSink {
        fn new() -> Self {
            let sink = Self {
                state: Arc::new(Mutex::new(FakeState {
                    queue: VecDeque::new(),
                    heard: Vec::new(),
                    volume: 1.0,
                })),
                played: Arc::default(),
            };
            let clock = sink.clone();
            thread::spawn(move || {
                loop {
                    thread::sleep(Duration::from_millis(1));
                    let mut s = clock.state.lock().unwrap();
                    let n = s.queue.len().min(16);
                    let volume = s.volume;
                    let frames: Vec<f32> = s.queue.drain(..n).map(|x| x * volume).collect();
                    s.heard.extend(frames);
                    clock.played.fetch_add(n as u64, Ordering::AcqRel);
                    if Arc::strong_count(&clock.state) == 1 {
                        break;
                    }
                }
            });
            sink
        }
    }

    impl OutputSink for FakeSink {
        fn sample_rate(&self) -> u32 {
            16_000
        }
        fn channels(&self) -> u16 {
            1
        }
        fn free_frames(&self) -> usize {
            1_600usize.saturating_sub(self.state.lock().unwrap().queue.len())
        }
        fn push(&mut self, samples: &[f32]) {
            self.state.lock().unwrap().queue.extend(samples);
        }
        fn flush(&mut self) {
            self.state.lock().unwrap().queue.clear();
        }
        fn played_frames(&self) -> u64 {
            self.played.load(Ordering::Acquire)
        }
        fn set_volume(&mut self, volume: f32) {
            self.state.lock().unwrap().volume = volume;
        }
    }

    /// 値 = フレーム番号 の音声。
    struct Ramp(u64);

    impl AudioReader for Ramp {
        fn sample_rate(&self) -> u32 {
            16_000
        }
        fn channels(&self) -> u16 {
            1
        }
        fn frames(&self) -> u64 {
            self.0
        }
        fn read_at(
            &mut self,
            start: u64,
            max: usize,
            out: &mut Vec<f32>,
        ) -> Result<usize, AudioError> {
            let n = (self.0.saturating_sub(start) as usize).min(max);
            out.extend((start..start + n as u64).map(|i| i as f32));
            Ok(n)
        }
    }

    fn player() -> (Player, FakeSink, mpsc::Receiver<PlayerReport>) {
        let sink = FakeSink::new();
        let (tx, rx) = mpsc::channel();
        let player = Player::start(
            Box::new(sink.clone()),
            Box::new(move |r| {
                let _ = tx.send(r);
            }),
        )
        .unwrap();
        (player, sink, rx)
    }

    #[test]
    fn plays_a_range_to_the_end_and_reports() {
        let (player, sink, rx) = player();
        let range = PlayRange {
            start: 1_000,
            end: 2_600,
            looping: false,
        };
        player.play(Box::new(Ramp(100_000)), range);
        let mut positions = Vec::new();
        loop {
            match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                PlayerReport::Position(p) => positions.push(p),
                PlayerReport::Ended => break,
                PlayerReport::Failed(e) => panic!("{e}"),
            }
        }
        let heard = sink.state.lock().unwrap().heard.clone();
        let expected: Vec<f32> = (1_000..2_600).map(|i| i as f32).collect();
        assert_eq!(heard, expected);
        assert!(
            positions.iter().all(|p| (1_000..2_600).contains(p)),
            "{positions:?}"
        );
        assert!(positions.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn switching_the_loop_target_discards_queued_audio() {
        let (player, sink, rx) = player();
        player.play(
            Box::new(Ramp(100_000)),
            PlayRange {
                start: 0,
                end: 800,
                looping: true,
            },
        );
        thread::sleep(Duration::from_millis(120));
        player.set_range(
            PlayRange {
                start: 50_000,
                end: 50_800,
                looping: true,
            },
            false,
        );
        thread::sleep(Duration::from_millis(30));
        let switched = sink.state.lock().unwrap().heard.len();
        thread::sleep(Duration::from_millis(150));
        player.stop();
        let heard = sink.state.lock().unwrap().heard.clone();
        // 切り替え後に鳴ったのは新しい範囲だけ（古いループの残りを鳴らさない）。
        let after = &heard[switched..];
        assert_ne!(after.len(), 0);
        assert!(
            after.iter().all(|v| (50_000.0..50_800.0).contains(v)),
            "{:?}",
            &after[..10]
        );
        // 新しい範囲の先頭から鳴らし、範囲内でループしている。
        assert!(heard.iter().any(|v| (*v - 50_000.0).abs() < 0.5));
        drop(rx);
    }

    #[test]
    fn volume_applies_immediately_and_stop_silences() {
        let (player, sink, _rx) = player();
        player.set_volume(0.5);
        player.play(
            Box::new(Ramp(100_000)),
            PlayRange {
                start: 10_000,
                end: 10_100,
                looping: true,
            },
        );
        thread::sleep(Duration::from_millis(60));
        player.stop();
        thread::sleep(Duration::from_millis(20));
        let heard = sink.state.lock().unwrap().heard.clone();
        assert!(heard.iter().all(|v| (5_000.0..5_050.0).contains(v)));
        let before = heard.len();
        thread::sleep(Duration::from_millis(30));
        assert_eq!(sink.state.lock().unwrap().heard.len(), before);
    }
}
