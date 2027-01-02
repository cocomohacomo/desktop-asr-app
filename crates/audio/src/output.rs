//! 再生の出力先（cpal）。
//!
//! 出力コールバックはリングバッファから取り出して音量を掛けるだけにする（確保・ロックなし）。
//! 溜まった音声を捨てるときは、コールバック側で捨てたことを確認してから戻る
//! （確認前に送った新しい音声まで捨てないため）。ストリームは専用スレッドが持つ。

use messages::tr;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::AudioError;
use crate::device_worker::DeviceWorkers;
use crate::player::OutputSink;

/// 出力に溜める長さ（ミリ秒）。シーク・切り替えの遅れと途切れにくさの釣り合い。
const QUEUE_MS: u32 = 100;

/// デバイスを開くのを待つ上限。
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);

/// ストリームの片付けを待つ上限。
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

/// 使用中の 1 本と、応答しないまま手放したもの。
static WORKERS: DeviceWorkers = DeviceWorkers::new(|| tr!("audioOutput.workers"), 4);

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
    workers: &'static DeviceWorkers,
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
    /// 既定の出力デバイスを開く。デバイスが応答しなければ [`OPEN_TIMEOUT`] であきらめる。
    pub fn open_default() -> Result<Self, AudioError> {
        Self::open_with(&WORKERS, OPEN_TIMEOUT, open_stream)
    }

    /// `open` は専用スレッドで呼び、返したストリームもそのスレッドで破棄する。
    fn open_with<S: 'static>(
        workers: &'static DeviceWorkers,
        limit: Duration,
        open: impl FnOnce(&Arc<Shared>) -> Result<Opened<S>, AudioError> + Send + 'static,
    ) -> Result<Self, AudioError> {
        // 手放した後に終わったスレッドを片付けてから、枠を予約する。
        workers.orphaned();
        let Some(slot) = workers.reserve() else {
            return Err(AudioError::Device(tr!("audioOutput.deviceworkers").into()));
        };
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
            .spawn(move || {
                // 枠はスレッドの終わりまで持つ（open がタイムアウトしても、片付けまで数える）。
                let _slot = slot;
                match open(&thread_shared) {
                    Ok((stream, producer, rate, channels)) => {
                        let _ = ready_tx.send(Ok((producer, rate, channels)));
                        // 止める合図（`stop` の破棄）まで、ストリームを生かしておく。
                        let _ = stop_rx.recv();
                        drop(stream);
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                    }
                }
            })
            .map_err(|e| AudioError::Device(tr!("audioOutput.deviceworkers2", e = e)))?;
        // 待ちきれなければ `stop_tx` がここで落ち、後から開けたストリームもすぐ片付く。
        let (producer, rate, channels) = match ready_rx.recv_timeout(limit) {
            Ok(opened) => opened?,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                workers.join_within(worker, Duration::ZERO);
                return Err(AudioError::Device(tr!("audioOutput.deviceworkers3").into()));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(AudioError::Device(tr!("audioOutput.deviceworkers4").into()));
            }
        };
        Ok(Self {
            producer,
            shared,
            rate,
            channels,
            stop: Some(stop_tx),
            worker: Some(worker),
            workers,
        })
    }
}

impl Drop for DeviceOutput {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(worker) = self.worker.take() {
            self.workers.join_within(worker, CLOSE_TIMEOUT);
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

/// ストリーム・送り口・レート・チャンネル数。
type Opened<S = cpal::Stream> = (S, rtrb::Producer<f32>, u32, u16);

fn open_stream(shared: &Arc<Shared>) -> Result<Opened, AudioError> {
    let host = crate::host::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| AudioError::Device(tr!("audioOutput.openStream").into()))?;
    let supported = device
        .default_output_config()
        .map_err(|e| AudioError::Device(tr!("audioOutput.openStream2", e = e)))?;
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
        other => Err(AudioError::Device(tr!(
            "audioOutput.openStream3",
            other = other
        ))),
    }?;
    stream
        .play()
        .map_err(|e| AudioError::Device(tr!("audioOutput.openStream4", e = e)))?;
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
                    failure.get_or_insert_with(|| tr!("audioOutput.build", error = error));
                }
            },
            None,
        )
        .map_err(|e| AudioError::Device(tr!("audioOutput.openStream4", e = e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workers() -> &'static DeviceWorkers {
        Box::leak(Box::new(DeviceWorkers::new(|| "試験", 2)))
    }

    /// 破棄で知らせる、試験用のストリーム。`linger` だけ破棄に時間がかかる。
    struct FakeStream(mpsc::Sender<()>, Duration);

    impl Drop for FakeStream {
        fn drop(&mut self) {
            thread::sleep(self.1);
            let _ = self.0.send(());
        }
    }

    fn opened(stream: FakeStream) -> Opened<FakeStream> {
        (stream, rtrb::RingBuffer::new(16).0, 48_000, 2)
    }

    #[test]
    fn a_device_that_does_not_answer_is_given_up_and_closed_when_it_does() {
        let workers = workers();
        let (release, wait) = mpsc::channel::<()>();
        let (dropped, closed) = mpsc::channel();
        let result = DeviceOutput::open_with(workers, Duration::from_millis(50), move |_| {
            let _ = wait.recv();
            Ok(opened(FakeStream(dropped, Duration::ZERO)))
        });
        assert!(result.unwrap_err().to_string().contains("応答しません"));
        assert_eq!(workers.orphaned(), 1);
        // 後から開けたストリームは、そのまま片付く。
        release.send(()).unwrap();
        closed.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn outputs_stop_opening_at_the_worker_limit() {
        let workers = workers();
        let (release, wait) = mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        let open = || {
            let wait = Arc::clone(&wait);
            DeviceOutput::open_with(workers, Duration::from_millis(20), move |_| {
                let _ = wait.lock().unwrap().recv();
                Err::<Opened<()>, _>(AudioError::Device("開けません".into()))
            })
        };
        for _ in 0..5 {
            assert!(open().is_err());
        }
        assert_eq!(workers.active(), 2);
        drop(release);
    }

    #[test]
    fn dropping_an_output_closes_its_stream() {
        let (dropped, closed) = mpsc::channel();
        let output = DeviceOutput::open_with(workers(), Duration::from_secs(5), move |_| {
            Ok(opened(FakeStream(dropped, Duration::from_millis(20))))
        })
        .unwrap();
        assert!(closed.try_recv().is_err(), "使っている間は閉じない");
        drop(output);
        closed.try_recv().expect("閉じ終えてから戻る");
    }
}
