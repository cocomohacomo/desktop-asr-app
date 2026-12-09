//! マイク取得（cpal）。
//!
//! cpal の入力コールバックでは f32 へ変換してリングバッファへ入れるだけにし（確保・ロックなし）、
//! 録音スレッドが [`Source::read`] で取り出す。ストリームは専用スレッドが持つ
//! （ストリームが `Send` でない環境があるため）。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::AudioError;
use crate::recorder::{Source, SourceRead};

/// リングバッファの目標長（秒）。
const RING_SECONDS: usize = 4;
/// 形式・チャンネル数に関係なく、入力リングのメモリを最大`8 MiB`に抑える。
const MAX_RING_BYTES: usize = 8 * 1024 * 1024;

/// 入力デバイス。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputDevice {
    /// 保存して次回も同じデバイスを選ぶための ID。
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// 使える入力デバイスの一覧。
pub fn input_devices() -> Result<Vec<InputDevice>, AudioError> {
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|d| d.id().ok());
    let devices = host
        .input_devices()
        .map_err(|e| AudioError::Device(format!("入力デバイスを列挙できません: {e}")))?;
    Ok(devices
        .filter_map(|device| {
            let id = device.id().ok()?;
            let name = device
                .description()
                .map_or_else(|_| id.to_string(), |d| d.name().to_owned());
            Some(InputDevice {
                is_default: default.as_ref() == Some(&id),
                id: id.to_string(),
                name,
            })
        })
        .collect())
}

/// マイクの音源。
pub struct MicSource {
    consumer: rtrb::Consumer<f32>,
    rate: u32,
    channels: u16,
    name: String,
    shared: Arc<Shared>,
    stop: Option<mpsc::Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for MicSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MicSource")
            .field("rate", &self.rate)
            .field("channels", &self.channels)
            .field("name", &self.name)
            .field("dropped", &self.dropped_samples())
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Shared {
    /// デバイスが使えなくなった理由。
    failure: Mutex<Option<String>>,
    /// リングバッファが一杯で捨てたサンプル数。
    dropped: AtomicU64,
    /// 最初の欠落以降のサンプルを受け付けない（不連続な音声を連結しない）。
    overflowed: AtomicBool,
    stopped: AtomicBool,
}

impl MicSource {
    /// 入力デバイスを開いて取得を始める。`device_id` が無ければ既定のデバイス。
    pub fn open(device_id: Option<&str>) -> Result<Self, AudioError> {
        let (ready_tx, ready_rx) = mpsc::channel();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let shared = Arc::new(Shared::default());
        let thread_shared = Arc::clone(&shared);
        let device_id = device_id.map(str::to_owned);
        let worker = thread::Builder::new()
            .name("mic-capture".into())
            .spawn(move || {
                let opened = open_stream(device_id.as_deref(), &thread_shared);
                match opened {
                    Ok((stream, consumer, rate, channels, name)) => {
                        let _ = ready_tx.send(Ok((consumer, rate, channels, name)));
                        // 止める合図（または MicSource の破棄）まで、ストリームを生かしておく。
                        let _ = stop_rx.recv();
                        drop(stream);
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                    }
                }
            })
            .map_err(|e| AudioError::Device(format!("録音スレッドを起動できません: {e}")))?;
        let (consumer, rate, channels, name) = ready_rx
            .recv()
            .map_err(|_| AudioError::Device("録音デバイスを開けません。".into()))??;
        Ok(Self {
            consumer,
            rate,
            channels,
            name,
            shared,
            stop: Some(stop_tx),
            worker: Some(worker),
        })
    }

    /// リングバッファが一杯で捨てたサンプル数（0 であるべき）。
    pub fn dropped_samples(&self) -> u64 {
        self.shared.dropped.load(Ordering::Relaxed)
    }

    fn capture_failure(&self) -> Option<String> {
        let dropped = self.dropped_samples();
        (dropped > 0).then(|| {
            format!(
                "録音バッファが満杯になり {dropped} サンプルを取得できませんでした。音声の欠落を防ぐため録音を停止しました。"
            )
        })
    }

    fn close(&mut self) {
        self.shared.stopped.store(true, Ordering::Release);
        self.stop.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for MicSource {
    fn drop(&mut self) {
        self.close();
    }
}

impl Source for MicSource {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn device_name(&self) -> Option<String> {
        Some(self.name.clone())
    }

    fn read(&mut self, out: &mut Vec<f32>, wait: Duration) -> SourceRead {
        let deadline = Instant::now() + wait;
        loop {
            let available = self.consumer.slots();
            if available > 0 {
                if let Ok(chunk) = self.consumer.read_chunk(available) {
                    let (a, b) = chunk.as_slices();
                    out.extend_from_slice(a);
                    out.extend_from_slice(b);
                    chunk.commit_all();
                }
                if let Some(message) = self.capture_failure() {
                    return SourceRead::Failed(message);
                }
                return SourceRead::Ok;
            }
            if let Some(message) = self.capture_failure() {
                return SourceRead::Failed(message);
            }
            if self.worker.is_none() {
                return SourceRead::Ended;
            }
            if let Some(message) = self.shared.failure.lock().map_or(None, |f| f.clone()) {
                return SourceRead::Failed(message);
            }
            if Instant::now() >= deadline {
                return SourceRead::Ok;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn stop(&mut self) {
        // ストリームを止めてから残りを読み出せるよう、先にスレッドを終える。
        self.close();
    }
}

type Opened = (cpal::Stream, rtrb::Consumer<f32>, u32, u16, String);

fn open_stream(device_id: Option<&str>, shared: &Arc<Shared>) -> Result<Opened, AudioError> {
    let host = cpal::default_host();
    let device = match device_id {
        Some(id) => {
            let id = id
                .parse()
                .map_err(|e| AudioError::Device(format!("デバイス ID が不正です: {e}")))?;
            host.device_by_id(&id)
        }
        None => host.default_input_device(),
    }
    .ok_or_else(|| AudioError::Device("録音デバイスが見つかりません。".into()))?;
    let name = device
        .description()
        .map_or_else(|_| "不明なデバイス".to_owned(), |d| d.name().to_owned());
    let supported = device
        .default_input_config()
        .map_err(|e| AudioError::Device(format!("録音形式を取得できません: {e}")))?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let rate = config.sample_rate;
    let channels = config.channels;
    if rate == 0
        || rate > crate::journal::MAX_SAMPLE_RATE
        || channels == 0
        || channels > crate::journal::MAX_CHANNELS
    {
        return Err(AudioError::Format(
            "録音の入力形式が対応範囲外です。".into(),
        ));
    }
    let capacity = ring_capacity(rate, channels);
    if capacity == 0 {
        return Err(AudioError::Format(
            "録音の入力バッファ長が不正です。".into(),
        ));
    }
    let (producer, consumer) = rtrb::RingBuffer::new(capacity);

    let stream = match format {
        SampleFormat::I8 => build::<i8>(&device, &config, producer, shared),
        SampleFormat::I16 => build::<i16>(&device, &config, producer, shared),
        SampleFormat::I32 => build::<i32>(&device, &config, producer, shared),
        SampleFormat::U8 => build::<u8>(&device, &config, producer, shared),
        SampleFormat::U16 => build::<u16>(&device, &config, producer, shared),
        SampleFormat::U32 => build::<u32>(&device, &config, producer, shared),
        SampleFormat::F32 => build::<f32>(&device, &config, producer, shared),
        SampleFormat::F64 => build::<f64>(&device, &config, producer, shared),
        other => Err(AudioError::Device(format!("未対応の録音形式です: {other}"))),
    }?;
    stream
        .play()
        .map_err(|e| AudioError::Device(format!("録音を開始できません: {e}")))?;
    Ok((stream, consumer, rate, channels, name))
}

fn ring_capacity(rate: u32, channels: u16) -> usize {
    let channels = usize::from(channels);
    if channels == 0 {
        return 0;
    }
    let target = usize::try_from(rate)
        .ok()
        .and_then(|rate| rate.checked_mul(channels))
        .and_then(|samples| samples.checked_mul(RING_SECONDS))
        .unwrap_or(usize::MAX);
    let max_samples = MAX_RING_BYTES / std::mem::size_of::<f32>();
    let samples = target.min(max_samples);
    samples / channels * channels
}

fn writable_samples(available: usize, incoming: usize, channels: usize) -> usize {
    let channels = channels.max(1);
    available.min(incoming) / channels * channels
}

fn push_samples<T>(producer: &mut rtrb::Producer<f32>, data: &[T], channels: usize, shared: &Shared)
where
    T: SizedSample,
    f32: FromSample<T>,
{
    // 欠落発生後のサンプルを追加すると、時間軸に穴がある音声を
    // 連続したPCMとして扱ってしまう。最初の欠落点で入力を打ち切る。
    if shared.overflowed.load(Ordering::Acquire) {
        shared
            .dropped
            .fetch_add(data.len() as u64, Ordering::Relaxed);
        return;
    }

    // ステレオ等で片チャンネルだけをリングへ入れない。
    let room = writable_samples(producer.slots(), data.len(), channels);
    let mut written = 0;
    if room > 0
        && let Ok(chunk) = producer.write_chunk_uninit(room)
    {
        chunk.fill_from_iter(data[..room].iter().map(|s| s.to_sample::<f32>()));
        written = room;
    }
    if written < data.len() {
        shared.overflowed.store(true, Ordering::Release);
        shared
            .dropped
            .fetch_add((data.len() - written) as u64, Ordering::Relaxed);
    }
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut producer: rtrb::Producer<f32>,
    shared: &Arc<Shared>,
) -> Result<cpal::Stream, AudioError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels);
    let data_shared = Arc::clone(shared);
    let error_shared = Arc::clone(shared);
    device
        .build_input_stream::<T, _, _>(
            *config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                push_samples(&mut producer, data, channels, &data_shared);
            },
            move |error: cpal::Error| {
                use cpal::ErrorKind as K;
                // 一時的な取りこぼし等は録音を止めない。デバイスを失ったときだけ失敗にする。
                if matches!(
                    error.kind(),
                    K::DeviceNotAvailable | K::StreamInvalidated | K::BackendError
                ) && !error_shared.stopped.load(Ordering::Acquire)
                    && let Ok(mut failure) = error_shared.failure.lock()
                {
                    failure.get_or_insert_with(|| {
                        format!("録音デバイスを使えなくなりました: {error}")
                    });
                }
            },
            None,
        )
        .map_err(|e| AudioError::Device(format!("録音を開始できません: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_capacity_respects_memory_limit() {
        assert_eq!(ring_capacity(48_000, 2), 48_000 * 2 * RING_SECONDS);
        assert_eq!(
            ring_capacity(
                crate::journal::MAX_SAMPLE_RATE,
                crate::journal::MAX_CHANNELS
            ),
            MAX_RING_BYTES / std::mem::size_of::<f32>()
        );
        assert_eq!(ring_capacity(48_000, 0), 0);
    }

    #[test]
    fn ring_writes_only_complete_interleaved_frames() {
        assert_eq!(writable_samples(1, 8, 2), 0);
        assert_eq!(writable_samples(3, 8, 2), 2);
        assert_eq!(writable_samples(8, 7, 2), 6);
        assert_eq!(writable_samples(8, 8, 1), 8);
    }

    #[test]
    fn overflow_stops_accepting_samples_after_the_first_gap() {
        let (mut producer, mut consumer) = rtrb::RingBuffer::<f32>::new(4);
        let shared = Shared::default();

        push_samples(&mut producer, &[1.0, 2.0, 3.0, 4.0], 2, &shared);
        assert_eq!(consumer.slots(), 4);

        // 余地がないため、このコールバックで欠落が発生して入力を閉じる。
        push_samples(&mut producer, &[5.0, 6.0], 2, &shared);
        assert!(shared.overflowed.load(Ordering::Acquire));
        assert_eq!(shared.dropped.load(Ordering::Relaxed), 2);

        // 先にリング内の連続した音声だけを回収する。
        let available = consumer.slots();
        let chunk = consumer.read_chunk(available).unwrap();
        let (first, second) = chunk.as_slices();
        let mut drained = first.to_vec();
        drained.extend_from_slice(second);
        assert_eq!(drained, vec![1.0, 2.0, 3.0, 4.0]);
        chunk.commit_all();

        // リングに空きが戻っても、欠落後の音声は受け付けない。
        push_samples(&mut producer, &[7.0, 8.0], 2, &shared);
        assert_eq!(consumer.slots(), 0);
        assert_eq!(shared.dropped.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn ring_overflow_is_reported_as_capture_failure() {
        let shared = Arc::new(Shared::default());
        shared.dropped.store(17, Ordering::Relaxed);
        let mut source = MicSource {
            consumer: rtrb::RingBuffer::<f32>::new(8).1,
            rate: 48_000,
            channels: 2,
            name: "test".into(),
            shared,
            stop: None,
            worker: None,
        };
        let mut out = Vec::new();
        assert!(matches!(
            Source::read(&mut source, &mut out, Duration::ZERO),
            SourceRead::Failed(message) if message.contains("17 サンプル")
        ));
    }
}
