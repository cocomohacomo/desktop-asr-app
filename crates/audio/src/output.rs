//! 再生の出力先（cpal）。
//!
//! 出力コールバックはリングバッファから取り出して音量を掛けるだけにする（確保・ロックなし）。
//! 溜まった音声を捨てるときは、コールバック側で捨てたことを確認してから戻る
//! （確認前に送った新しい音声まで捨てないため）。ストリームは専用スレッドが持つ。

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::AudioError;
use crate::player::OutputSink;

/// 出力に溜める長さ（ミリ秒）。シーク・切り替えの遅れと途切れにくさの釣り合い。
const QUEUE_MS: u32 = 100;

struct Shared {
    flush_requested: AtomicU64,
    flush_done: AtomicU64,
    played: AtomicU64,
    volume: AtomicU32,
    failure: Mutex<Option<String>>,
}

/// 既定の出力デバイスへの出力。
pub struct DeviceOutput {
    producer: rtrb::Producer<f32>,
    shared: Arc<Shared>,
    rate: u32,
    channels: u16,
    stop: Option<mpsc::Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for DeviceOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceOutput")
            .field("rate", &self.rate)
            .field("channels", &self.channels)
            .finish_non_exhaustive()
    }
}

impl DeviceOutput {
    /// 既定の出力デバイスを開く。
    pub fn open_default() -> Result<Self, AudioError> {
        let shared = Arc::new(Shared {
            flush_requested: AtomicU64::new(0),
            flush_done: AtomicU64::new(0),
            played: AtomicU64::new(0),
            volume: AtomicU32::new(1.0f32.to_bits()),
            failure: Mutex::new(None),
        });
        let (ready_tx, ready_rx) = mpsc::channel();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let thread_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("audio-output".into())
            .spawn(move || match open_stream(&thread_shared) {
                Ok((stream, producer, rate, channels)) => {
                    let _ = ready_tx.send(Ok((producer, rate, channels)));
                    let _ = stop_rx.recv();
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| AudioError::Device(format!("再生スレッドを起動できません: {e}")))?;
        let (producer, rate, channels) = ready_rx
            .recv()
            .map_err(|_| AudioError::Device("再生デバイスを開けません。".into()))??;
        Ok(Self {
            producer,
            shared,
            rate,
            channels,
            stop: Some(stop_tx),
            worker: Some(worker),
        })
    }
}

impl Drop for DeviceOutput {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl OutputSink for DeviceOutput {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn free_frames(&self) -> usize {
        self.producer.slots() / usize::from(self.channels)
    }

    fn push(&mut self, samples: &[f32]) {
        let n = samples.len().min(self.producer.slots());
        let n = n - n % usize::from(self.channels);
        if let Ok(chunk) = self.producer.write_chunk_uninit(n) {
            chunk.fill_from_iter(samples[..n].iter().copied());
        }
    }

    fn flush(&mut self) {
        let request = self.shared.flush_requested.fetch_add(1, Ordering::AcqRel) + 1;
        // コールバックが捨て終えるのを待つ（止まったデバイスでは待ち切らない）。
        let deadline = Instant::now() + Duration::from_millis(200);
        while self.shared.flush_done.load(Ordering::Acquire) < request && Instant::now() < deadline
        {
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn played_frames(&self) -> u64 {
        self.shared.played.load(Ordering::Acquire)
    }

    fn set_volume(&mut self, volume: f32) {
        self.shared
            .volume
            .store(volume.to_bits(), Ordering::Release);
    }

    fn failure(&self) -> Option<String> {
        self.shared.failure.lock().ok().and_then(|f| f.clone())
    }

    fn reopen(&mut self) -> Result<(), AudioError> {
        let volume = f32::from_bits(self.shared.volume.load(Ordering::Acquire));
        *self = Self::open_default()?;
        self.set_volume(volume);
        Ok(())
    }
}

type Opened = (cpal::Stream, rtrb::Producer<f32>, u32, u16);

fn open_stream(shared: &Arc<Shared>) -> Result<Opened, AudioError> {
    let host = crate::host::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| AudioError::Device("再生デバイスが見つかりません。".into()))?;
    let supported = device
        .default_output_config()
        .map_err(|e| AudioError::Device(format!("再生形式を取得できません: {e}")))?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let (rate, channels) = (config.sample_rate, config.channels);
    let capacity = (rate * QUEUE_MS / 1000) as usize * usize::from(channels);
    let (producer, consumer) = rtrb::RingBuffer::new(capacity);
    let stream = match format {
        SampleFormat::I16 => build::<i16>(&device, &config, consumer, shared),
        SampleFormat::I32 => build::<i32>(&device, &config, consumer, shared),
        SampleFormat::U16 => build::<u16>(&device, &config, consumer, shared),
        SampleFormat::F32 => build::<f32>(&device, &config, consumer, shared),
        SampleFormat::F64 => build::<f64>(&device, &config, consumer, shared),
        other => Err(AudioError::Device(format!("未対応の再生形式です: {other}"))),
    }?;
    stream
        .play()
        .map_err(|e| AudioError::Device(format!("再生を開始できません: {e}")))?;
    Ok((stream, producer, rate, channels))
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut consumer: rtrb::Consumer<f32>,
    shared: &Arc<Shared>,
) -> Result<cpal::Stream, AudioError>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels);
    let data_shared = Arc::clone(shared);
    let error_shared = Arc::clone(shared);
    let mut flushed = 0u64;
    device
        .build_output_stream::<T, _, _>(
            *config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let requested = data_shared.flush_requested.load(Ordering::Acquire);
                if requested != flushed {
                    let n = consumer.slots();
                    if let Ok(chunk) = consumer.read_chunk(n) {
                        chunk.commit_all();
                    }
                    flushed = requested;
                    data_shared.flush_done.store(requested, Ordering::Release);
                }
                let volume = f32::from_bits(data_shared.volume.load(Ordering::Acquire));
                let available = consumer.slots().min(data.len());
                let available = available - available % channels;
                let mut written = 0;
                if let Ok(chunk) = consumer.read_chunk(available) {
                    let (a, b) = chunk.as_slices();
                    for (dst, src) in data.iter_mut().zip(a.iter().chain(b)) {
                        *dst = T::from_sample(src * volume);
                        written += 1;
                    }
                    chunk.commit_all();
                }
                for dst in &mut data[written..] {
                    *dst = T::EQUILIBRIUM;
                }
                data_shared
                    .played
                    .fetch_add((written / channels) as u64, Ordering::AcqRel);
            },
            move |error: cpal::Error| {
                use cpal::ErrorKind as K;
                if matches!(
                    error.kind(),
                    K::DeviceNotAvailable | K::StreamInvalidated | K::BackendError
                ) && let Ok(mut failure) = error_shared.failure.lock()
                {
                    failure.get_or_insert_with(|| {
                        format!("再生デバイスを使えなくなりました: {error}")
                    });
                }
            },
            None,
        )
        .map_err(|e| AudioError::Device(format!("再生を開始できません: {e}")))
}
