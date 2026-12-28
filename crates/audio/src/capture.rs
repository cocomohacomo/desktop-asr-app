//! マイク取得（cpal）。
//!
//! cpal の入力コールバックでは f32 へ変換してリングバッファへ入れるだけにし（確保・ロックなし）、
//! 録音スレッドが [`Source::read`] で取り出す。ストリームは専用スレッドが持つ
//! （ストリームが `Send` でない環境があるため）。

use crate::host::{self, default_host};
use crate::{
    InputDevice, LOOPBACK_DEFAULT, LOOPBACK_PREFIX, MIC_DEFAULT, MeetingInput, MeetingSource,
    loopback_silence_deficit, loopback_target, meeting_targets,
};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::AudioError;
use crate::recorder::{Source, SourceRead};

/// リングバッファの長さ（秒）。録音スレッドが詰まってもこの間は取りこぼさない。
const RING_SECONDS: usize = 4;

/// デバイスを開くのを待つ上限。OS の音声の層が応答しないとき、呼び出し元（コア）まで止めない。
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);

/// ストリームの片付けを待つ上限。過ぎたら取得スレッドを手放して先へ進む（録音の停止を戻らなくしない）。
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

/// ループバックで音が来ないとき、どれだけ遅れたら無音で埋めるか（届く間隔の揺らぎより長く）。
const LOOPBACK_SLACK: Duration = Duration::from_millis(250);

/// ループバックの音がこれだけ途切れたら、次に届いた音の前を無音で埋めて位置を合わせる。
const LOOPBACK_IDLE: Duration = Duration::from_millis(100);

/// 使える入力デバイスの一覧。ループバックを取れる OS では、PC の出力音（既定の出力と各出力デバイス）も並べる。
pub fn input_devices() -> Result<Vec<InputDevice>, AudioError> {
    let mut devices = microphones()?;
    if let Some(host) = host::loopback_host() {
        devices.extend(loopback_devices(&host));
    }
    Ok(devices)
}

/// PC の出力音（ループバック）を取れるか。Windows（WASAPI）、macOS 14.6 以降（CoreAudio）、
/// Linux は PulseAudio（PipeWire の互換を含む）が動いているときに取れる（止まっていれば開くときに失敗する）。
pub fn loopback_supported() -> bool {
    host::LOOPBACK_AVAILABLE
}

/// 入力を ID で開く。無し・[`MIC_DEFAULT`] は既定のマイク、`meeting:` は Web会議（マイクと PC の音）、
/// それ以外は [`MicSource::open`] と同じ。
pub fn open_input(id: Option<&str>) -> Result<Box<dyn Source>, AudioError> {
    let id = id.filter(|id| *id != MIC_DEFAULT);
    let Some((mic, output)) = id.and_then(meeting_targets) else {
        return MicSource::open(id).map(|source| Box::new(source) as Box<dyn Source>);
    };
    let mic = meeting_input("マイク", mic.map(str::to_owned), None);
    let output = meeting_input(
        "PC の音",
        output.map(|id| format!("{LOOPBACK_PREFIX}{id}")),
        Some(LOOPBACK_DEFAULT),
    );
    MeetingSource::open(mic, output).map(|source| Box::new(source) as Box<dyn Source>)
}

/// Web会議の片側。選んだデバイス（無ければ `fallback`）を開き、途中で失ったら `fallback` でもよい。
fn meeting_input(
    label: &'static str,
    chosen: Option<String>,
    fallback: Option<&'static str>,
) -> MeetingInput {
    MeetingInput {
        label,
        required: chosen.is_some(),
        open: Arc::new(move |again| {
            let id = chosen.as_deref().or(fallback);
            MicSource::open_with(id, true)
                .or_else(|e| {
                    if again && chosen.is_some() {
                        MicSource::open_with(fallback, true)
                    } else {
                        Err(e)
                    }
                })
                .map(|source| Box::new(source) as Box<dyn Source>)
        }),
    }
}

/// 出力デバイスを、その音を取る入力として並べる（先頭は既定の出力）。列挙に失敗しても空で返す（マイクは使える）。
fn loopback_devices(host: &cpal::Host) -> Vec<InputDevice> {
    let default = host.default_output_device();
    let default_id = default.as_ref().and_then(|d| d.id().ok());
    let describe = |device: &cpal::Device| {
        device
            .description()
            .map_or_else(|_| "不明な出力".to_owned(), |d| d.name().to_owned())
    };
    let mut list = Vec::new();
    if let Some(device) = &default {
        let config = device.default_output_config().ok();
        list.push(InputDevice {
            id: LOOPBACK_DEFAULT.to_owned(),
            name: format!("PC の音（既定の出力: {}）", describe(device)),
            is_default: false,
            channels: config.as_ref().map(cpal::SupportedStreamConfig::channels),
            sample_rate: config
                .as_ref()
                .map(cpal::SupportedStreamConfig::sample_rate),
            loopback: true,
        });
    }
    if let Ok(outputs) = host.output_devices() {
        for device in outputs {
            let Ok(id) = device.id() else { continue };
            let config = device.default_output_config().ok();
            list.push(InputDevice {
                id: format!("{LOOPBACK_PREFIX}{id}"),
                name: format!(
                    "PC の音: {}{}",
                    describe(&device),
                    if default_id.as_ref() == Some(&id) {
                        "（既定）"
                    } else {
                        ""
                    }
                ),
                is_default: false,
                channels: config.as_ref().map(cpal::SupportedStreamConfig::channels),
                sample_rate: config
                    .as_ref()
                    .map(cpal::SupportedStreamConfig::sample_rate),
                loopback: true,
            });
        }
    }
    list
}

/// マイク（入力デバイス）の一覧。
fn microphones() -> Result<Vec<InputDevice>, AudioError> {
    let host = default_host();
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
            // ALSA の説明は「Default ALSA Output …」で、出力のように見える。
            #[cfg(target_os = "linux")]
            let name = if host::follows_system_default(&id.to_string()) {
                format!("OS の既定のマイク（{}）", id.id())
            } else {
                name
            };
            let config = device.default_input_config().ok();
            Some(InputDevice {
                is_default: default.as_ref() == Some(&id),
                id: id.to_string(),
                name,
                channels: config.as_ref().map(cpal::SupportedStreamConfig::channels),
                sample_rate: config
                    .as_ref()
                    .map(cpal::SupportedStreamConfig::sample_rate),
                loopback: false,
            })
        })
        .collect())
}

/// マイクの音源。
pub struct MicSource {
    consumer: rtrb::Consumer<f32>,
    rate: u32,
    channels: u16,
    /// Cumulative dropped frames already surfaced to the recorder as an ordered gap.
    reported_dropped_frames: u64,
    name: String,
    shared: Arc<Shared>,
    stop: Option<mpsc::Sender<()>>,
    worker: Option<JoinHandle<()>>,
    /// ループバックのとき、音が来ないあいだを無音で埋めるための時計。
    loopback: Option<LoopbackClock>,
}

/// ループバックの時間軸（開始時刻と、ここまでに渡したフレーム数）。
struct LoopbackClock {
    started: Instant,
    emitted_frames: u64,
    /// 最後に音が届いた時刻。
    last_data: Instant,
    /// うち、デバイスから届いたフレーム数と、無音で埋めたフレーム数（診断用, S1-003）。
    device_frames: u64,
    synthetic_frames: u64,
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
pub(crate) struct Shared {
    /// デバイスが使えなくなった理由。
    failure: Mutex<Option<String>>,
    /// リングバッファが一杯で捨てたサンプル数。
    dropped: AtomicU64,
    stopped: AtomicBool,
}

impl MicSource {
    /// 入力デバイスを開いて取得を始める。`device_id` が無ければ既定のデバイス。
    /// `loopback:` で始まる ID は、その出力デバイス（`loopback:default` は既定の出力）の音を取る。
    pub fn open(device_id: Option<&str>) -> Result<Self, AudioError> {
        Self::open_with(device_id, false)
    }

    /// `beside_computer` は PC の音と同時に録るマイクか（PC の音がマイクの代わりになったら失敗にする）。
    fn open_with(device_id: Option<&str>, beside_computer: bool) -> Result<Self, AudioError> {
        // 完了済み orphan を回収してから、起動中を含むワーカー枠を原子的に予約する。
        orphaned_capture_threads();
        let Some(reservation) = CaptureWorkerReservation::acquire(&ACTIVE_CAPTURE_WORKERS) else {
            eprintln!(
                "audio: 取得ワーカーが上限です（稼働中 {} 本・手放したもの {} 本）",
                active_capture_workers(),
                orphaned_capture_threads()
            );
            return Err(AudioError::Device(
                "録音デバイスが前の録音の片付けから戻っていません。アプリを再起動してから録音してください。".into(),
            ));
        };
        let (ready_tx, ready_rx) = mpsc::channel();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let shared = Arc::new(Shared::default());
        let thread_shared = Arc::clone(&shared);
        let device_id_is_loopback = device_id.is_some_and(|id| loopback_target(id).is_some());
        let device_id = device_id.map(str::to_owned);
        let worker = match thread::Builder::new()
            .name("mic-capture".into())
            .spawn(move || {
                // 枠はスレッドの終わりまで持つ（open がタイムアウトしても、片付けまで数える）。
                let _reservation = reservation;
                let mut watch = Watch::new(device_id.as_deref(), beside_computer);
                let opened = match watch.problem(None) {
                    Some(reason) => Err(AudioError::Device(reason)),
                    None => open_stream(device_id.as_deref(), &thread_shared),
                };
                match opened {
                    Ok((stream, consumer, rate, channels, name)) => {
                        let _ = ready_tx.send(Ok((consumer, rate, channels, name)));
                        // 止める合図（または MicSource の破棄）まで、ストリームを生かしておく。
                        hold_stream(&stop_rx, &mut watch, &stream, &thread_shared);
                        drop(stream);
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                    }
                }
            }) {
            Ok(worker) => worker,
            Err(e) => {
                // 起動できなかったクロージャは捨てられ、持っていた予約枠もそこで返る。
                return Err(AudioError::Device(format!(
                    "録音スレッドを起動できません: {e}"
                )));
            }
        };
        // 待ちきれなければ `stop_tx` がここで落ち、後から開けたストリームもすぐ片付く。
        let (consumer, rate, channels, name) = match ready_rx.recv_timeout(OPEN_TIMEOUT) {
            Ok(Ok(opened)) => opened,
            Ok(Err(error)) => {
                let _ = worker.join();
                return Err(error);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // open_stream が OS/driver 内で止まっていても、ハンドルを捨てず上限管理下に残す。
                join_within(worker, CLOSE_TIMEOUT);
                return Err(AudioError::Device(
                    "録音デバイスが応答しません。デバイスの接続や、ほかのアプリが使っていないかを確かめてください。"
                        .into(),
                ));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let _ = worker.join();
                return Err(AudioError::Device("録音デバイスを開けません。".into()));
            }
        };
        let loopback = device_id_is_loopback.then(|| LoopbackClock {
            started: Instant::now(),
            emitted_frames: 0,
            last_data: Instant::now(),
            device_frames: 0,
            synthetic_frames: 0,
        });
        Ok(Self {
            consumer,
            rate,
            channels,
            reported_dropped_frames: 0,
            name,
            shared,
            stop: Some(stop_tx),
            worker: Some(worker),
            loopback,
        })
    }

    /// リングバッファが一杯で捨てたサンプル数（0 であるべき）。
    pub fn dropped_samples(&self) -> u64 {
        self.shared.dropped.load(Ordering::Relaxed)
    }

    fn close(&mut self) {
        if let Some(clock) = &self.loopback
            && !self.shared.stopped.load(Ordering::Acquire)
        {
            eprintln!(
                "audio: ループバックの時間軸: 経過 {:.1} 秒・届いた {} フレーム・無音で埋めた {} フレーム",
                clock.started.elapsed().as_secs_f64(),
                clock.device_frames,
                clock.synthetic_frames
            );
        }
        self.shared.stopped.store(true, Ordering::Release);
        self.stop.take();
        if let Some(worker) = self.worker.take() {
            join_within(worker, CLOSE_TIMEOUT);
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

    fn dropped_frames(&self) -> u64 {
        self.dropped_samples() / u64::from(self.channels.max(1))
    }

    fn read(&mut self, out: &mut Vec<f32>, wait: Duration) -> SourceRead {
        let before = out.len();
        let dropped_before = self.reported_dropped_frames;
        let result = self.read_ring(out, wait);
        if let (Some(clock), SourceRead::Ok) = (self.loopback.as_mut(), &result) {
            let channels = u64::from(self.channels.max(1));
            let got = (out.len() - before) as u64 / channels
                + (self.reported_dropped_frames - dropped_before);
            clock.emitted_frames += got;
            clock.device_frames += got;
            if got > 0 {
                // 途切れた後の最初の音は、届いた時刻の位置に置く（無音で埋めるのを待っていた分だけ
                // 早い位置に入り、同時に録るマイクとずれるのを防ぐ）。
                if clock.last_data.elapsed() > LOOPBACK_IDLE {
                    let late = loopback_silence_deficit(
                        clock.started.elapsed(),
                        self.rate,
                        clock.emitted_frames,
                        Duration::ZERO,
                    )
                    .min(u64::from(self.rate) * 2);
                    if let Ok(samples) = usize::try_from(late * channels) {
                        out.splice(before..before, std::iter::repeat_n(0.0, samples));
                        clock.emitted_frames += late;
                        clock.synthetic_frames += late;
                    }
                }
                clock.last_data = Instant::now();
            }
            // 止める合図の後は埋めない（停止の待ちのあいだに時間軸が伸びないよう、終端を固定する）。
            if got == 0 && !self.shared.stopped.load(Ordering::Acquire) {
                // 何も再生していないあいだは届かないので、経過時間ぶんを無音で埋める（一度に最大 2 秒）。
                let deficit = loopback_silence_deficit(
                    clock.started.elapsed(),
                    self.rate,
                    clock.emitted_frames,
                    LOOPBACK_SLACK,
                )
                .min(u64::from(self.rate) * 2);
                // 最大 2 秒ぶんに抑えてあるので収まる。収まらなければ埋めず、数えもしない（S1-006）。
                if let Some(samples) = deficit
                    .checked_mul(channels)
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|&n| n > 0)
                {
                    out.resize(out.len() + samples, 0.0);
                    clock.emitted_frames += deficit;
                    clock.synthetic_frames += deficit;
                }
            }
        }
        result
    }

    fn stop(&mut self) {
        // ストリームを止めてから残りを読み出せるよう、先にスレッドを終える。
        self.close();
    }
}

impl MicSource {
    fn read_ring(&mut self, out: &mut Vec<f32>, wait: Duration) -> SourceRead {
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
                // The drained samples predate any overrun while the ring was full.
                // Snapshot the counter only after draining; Recorder inserts the gap
                // immediately after this batch and before the next read can expose newer data.
                self.reported_dropped_frames = self.dropped_frames();
                return SourceRead::Ok;
            }
            let dropped = self.dropped_frames();
            if dropped > self.reported_dropped_frames {
                self.reported_dropped_frames = dropped;
                return SourceRead::Ok;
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
}

/// 同時に存在できる取得ワーカーの総数（起動中・稼働中・片付け中・orphanを含む）。
/// orphanだけでなく通常稼働中のworkerも予約枠を占めるため、この名前で上限の意味を明確にする。
/// 上限に達したら新しいデバイスを開かず、OS音声層の停滞でスレッド/streamが増え続けるのを防ぐ。
/// Web会議はマイクと PC の音で 2 つ使うので、前の録音の片付けと重なる分を合わせて 4 つまで。
const MAX_ACTIVE_CAPTURE_WORKERS: usize = 4;

/// 起動中・稼働中・片付け中の取得ワーカー数。起動枠の予約と解放は原子的に行う。
static ACTIVE_CAPTURE_WORKERS: AtomicUsize = AtomicUsize::new(0);

/// 取得ワーカー 1 本ぶんの予約枠（S1-002）。確保は spawn の前に CAS で行うので同時 open でも
/// 上限を超えない。返すのは `Drop` だけ（spawn 失敗・open 失敗・タイムアウト・panic のどれでも同じ）。
struct CaptureWorkerReservation(&'static AtomicUsize);

impl CaptureWorkerReservation {
    fn acquire(counter: &'static AtomicUsize) -> Option<Self> {
        let mut active = counter.load(Ordering::Acquire);
        loop {
            if active >= MAX_ACTIVE_CAPTURE_WORKERS {
                return None;
            }
            match counter.compare_exchange_weak(
                active,
                active + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(Self(counter)),
                Err(observed) => active = observed,
            }
        }
    }
}

impl Drop for CaptureWorkerReservation {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// 起動中・稼働中・片付け中の取得ワーカーの数（診断用。手放したものの数は
/// [`orphaned_capture_threads`] で別に数える）。
fn active_capture_workers() -> usize {
    ACTIVE_CAPTURE_WORKERS.load(Ordering::Acquire)
}

/// 手放した取得スレッド。後から終わったものは開くときに片付ける。
static ORPHANS: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// 手放した取得スレッドのうち、終わったものを片付け、まだ終わらない数を返す。
pub fn orphaned_capture_threads() -> usize {
    let mut orphans = ORPHANS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (finished, running): (Vec<_>, Vec<_>) =
        orphans.drain(..).partition(JoinHandle::is_finished);
    for worker in finished {
        let _ = worker.join();
    }
    *orphans = running;
    orphans.len()
}

/// 取得スレッドの終わりを `limit` まで待つ。終わらなければ手放す（OS のストリームの破棄が戻らない
/// ことがあり、待ち続けると録音の停止・デバイスの切り替え・コアの応答まで止まる）。
fn join_within(worker: JoinHandle<()>, limit: Duration) {
    let deadline = Instant::now() + limit;
    while !worker.is_finished() {
        if Instant::now() >= deadline {
            let mut orphans = ORPHANS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            orphans.push(worker);
            eprintln!(
                "audio: 録音デバイスの片付けが {limit:?} で終わらないため、待たずに進めます（終わっていないもの {} 件）",
                orphans.len()
            );
            return;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let _ = worker.join();
}

/// 開いている入力。
enum Capture {
    Device(#[allow(dead_code)] cpal::Stream), // 破棄するまで生かしておくだけ
    #[cfg(target_os = "linux")]
    Monitor(crate::pulse::MonitorStream),
}

/// OS が知らせない変化（Linux の既定の出力・マイク、出力の取り外し）の見張り。ほかの OS では何もしない。
struct Watch {
    /// 既定の出力の音を取るときの、開いたときの出力。
    #[cfg(target_os = "linux")]
    output: Option<(Option<cpal::Host>, Option<cpal::DeviceId>)>,
    #[cfg(target_os = "linux")]
    microphone: Option<host::DefaultMicrophone>,
}

#[cfg(target_os = "linux")]
impl Watch {
    const INTERVAL: Option<Duration> = Some(Duration::from_millis(300));

    fn new(device_id: Option<&str>, beside_computer: bool) -> Self {
        let loopback = device_id.and_then(loopback_target).is_some();
        let mut watch = Self {
            output: (device_id == Some(LOOPBACK_DEFAULT)).then(|| (host::loopback_host(), None)),
            microphone: (beside_computer && !loopback)
                .then(|| host::DefaultMicrophone::follow(device_id))
                .flatten(),
        };
        let opened = watch.default_output();
        if let Some((_, output)) = &mut watch.output {
            *output = opened;
        }
        watch
    }

    fn default_output(&self) -> Option<cpal::DeviceId> {
        let (host, _) = self.output.as_ref()?;
        host.as_ref()?.default_output_device()?.id().ok()
    }

    /// 開き直しが要る変化があれば理由を返す。
    fn problem(&mut self, capture: Option<&Capture>) -> Option<String> {
        if let Some((_, opened)) = &self.output
            && self.default_output() != *opened
        {
            return Some("音の出力先が替わりました".into());
        }
        if let Some(Capture::Monitor(monitor)) = capture
            && !monitor.alive()
        {
            return Some("音の出力先を使えなくなりました".into());
        }
        self.microphone
            .as_mut()
            .is_some_and(host::DefaultMicrophone::is_computer_sound)
            .then(|| "マイクが見つかりません".into())
    }
}

#[cfg(not(target_os = "linux"))]
impl Watch {
    const INTERVAL: Option<Duration> = None;

    fn new(_device_id: Option<&str>, _beside_computer: bool) -> Self {
        Self {}
    }

    #[allow(clippy::unused_self, clippy::needless_pass_by_ref_mut)] // Linux と同じ形にする
    fn problem(&mut self, _capture: Option<&Capture>) -> Option<String> {
        None
    }
}

/// 止める合図までストリームを生かしておく。見張りが変化を見つけたら、失敗にして開き直させる。
fn hold_stream(stop: &mpsc::Receiver<()>, watch: &mut Watch, capture: &Capture, shared: &Shared) {
    if let Some(interval) = Watch::INTERVAL {
        while let Err(mpsc::RecvTimeoutError::Timeout) = stop.recv_timeout(interval) {
            if let Some(reason) = watch.problem(Some(capture)) {
                if let Ok(mut failure) = shared.failure.lock() {
                    failure.get_or_insert(reason);
                }
                break;
            }
        }
    }
    let _ = stop.recv();
}

type Opened = (Capture, rtrb::Consumer<f32>, u32, u16, String);

fn open_stream(device_id: Option<&str>, shared: &Arc<Shared>) -> Result<Opened, AudioError> {
    if let Some(target) = device_id.and_then(loopback_target) {
        return open_loopback(target, shared);
    }
    let host = default_host();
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
    start_stream(&device, supported, name, shared)
}

/// 出力デバイスの音を入力として開く（WASAPI は出力デバイスに入力ストリームを作るとループバックになる）。
fn open_loopback(target: Option<&str>, shared: &Arc<Shared>) -> Result<Opened, AudioError> {
    let Some(host) = host::loopback_host() else {
        return Err(AudioError::Device(
            if cfg!(target_os = "linux") {
                "音声サーバー（PipeWire か PulseAudio）につながりません。"
            } else {
                "この PC では PC の音を直接取れません。"
            }
            .into(),
        ));
    };
    let device = match target {
        Some(id) => {
            let id = id
                .parse()
                .map_err(|e| AudioError::Device(format!("デバイス ID が不正です: {e}")))?;
            host.device_by_id(&id)
        }
        None => host.default_output_device(),
    }
    .ok_or_else(|| AudioError::Device("音を取る出力デバイスが見つかりません。".into()))?;
    let name = device.description().map_or_else(
        |_| "PC の音".to_owned(),
        |d| format!("PC の音（{}）", d.name()),
    );
    #[cfg(target_os = "linux")]
    {
        let id = device
            .id()
            .map_err(|e| AudioError::Device(format!("出力デバイスを確かめられません: {e}")))?;
        let opened = crate::pulse::open_monitor(id.id(), shared)?;
        Ok((
            Capture::Monitor(opened.stream),
            opened.consumer,
            opened.rate,
            opened.channels,
            name,
        ))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let supported = device
            .default_output_config()
            .map_err(|e| AudioError::Device(format!("出力の形式を取得できません: {e}")))?;
        start_stream(&device, supported, name, shared)
    }
}

/// デバイスから届いた音をリングバッファへ入れる側（確保・ロックなし）。
pub(crate) struct Writer {
    producer: rtrb::Producer<f32>,
    shared: Arc<Shared>,
}

impl Writer {
    pub(crate) fn new(
        rate: u32,
        channels: u16,
        shared: &Arc<Shared>,
    ) -> Result<(Self, rtrb::Consumer<f32>), AudioError> {
        if rate == 0 || channels == 0 || channels > 32 {
            return Err(AudioError::Device(
                "録音デバイスの形式が対応範囲外です。".into(),
            ));
        }
        let capacity = usize::try_from(rate)
            .ok()
            .and_then(|r| r.checked_mul(usize::from(channels)))
            .and_then(|n| n.checked_mul(RING_SECONDS))
            .ok_or_else(|| AudioError::Device("録音バッファのサイズが大きすぎます。".into()))?;
        let (producer, consumer) = rtrb::RingBuffer::new(capacity);
        let shared = Arc::clone(shared);
        Ok((Self { producer, shared }, consumer))
    }

    /// `len` 個のサンプルを入れる。入りきらない分は捨てて数える。
    pub(crate) fn write(&mut self, len: usize, samples: impl Iterator<Item = f32>) {
        let room = self.producer.slots().min(len);
        if let Ok(chunk) = self.producer.write_chunk_uninit(room) {
            chunk.fill_from_iter(samples.take(room));
        }
        if room < len {
            self.shared
                .dropped
                .fetch_add((len - room) as u64, Ordering::Relaxed);
        }
    }
}

fn start_stream(
    device: &cpal::Device,
    supported: cpal::SupportedStreamConfig,
    name: String,
    shared: &Arc<Shared>,
) -> Result<Opened, AudioError> {
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let rate = config.sample_rate;
    let channels = config.channels;
    let (writer, consumer) = Writer::new(rate, channels, shared)?;

    let stream = match format {
        SampleFormat::I8 => build::<i8>(device, &config, writer, shared),
        SampleFormat::I16 => build::<i16>(device, &config, writer, shared),
        SampleFormat::I32 => build::<i32>(device, &config, writer, shared),
        SampleFormat::U8 => build::<u8>(device, &config, writer, shared),
        SampleFormat::U16 => build::<u16>(device, &config, writer, shared),
        SampleFormat::U32 => build::<u32>(device, &config, writer, shared),
        SampleFormat::F32 => build::<f32>(device, &config, writer, shared),
        SampleFormat::F64 => build::<f64>(device, &config, writer, shared),
        other => Err(AudioError::Device(format!("未対応の録音形式です: {other}"))),
    }?;
    stream
        .play()
        .map_err(|e| AudioError::Device(format!("録音を開始できません: {e}")))?;
    Ok((Capture::Device(stream), consumer, rate, channels, name))
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut writer: Writer,
    shared: &Arc<Shared>,
) -> Result<cpal::Stream, AudioError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let error_shared = Arc::clone(shared);
    device
        .build_input_stream::<T, _, _>(
            *config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                writer.write(data.len(), data.iter().map(|s| s.to_sample::<f32>()));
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
    fn concurrent_capture_worker_reservations_never_exceed_the_limit() {
        const CONTENDERS: usize = 8;
        let active_workers: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
        let start = Arc::new(std::sync::Barrier::new(CONTENDERS));
        let checked = Arc::new(std::sync::Barrier::new(CONTENDERS));
        let workers: Vec<_> = (0..CONTENDERS)
            .map(|_| {
                let start = Arc::clone(&start);
                let checked = Arc::clone(&checked);
                thread::spawn(move || {
                    start.wait();
                    let reservation = CaptureWorkerReservation::acquire(active_workers);
                    // Keep successful reservations alive until every contender has checked.
                    checked.wait();
                    let reserved = reservation.is_some();
                    drop(reservation);
                    reserved
                })
            })
            .collect();
        let reserved = workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .filter(|reserved| *reserved)
            .count();
        assert!(reserved > 0);
        assert!(reserved <= MAX_ACTIVE_CAPTURE_WORKERS);
        assert_eq!(active_workers.load(Ordering::Acquire), 0);
    }

    /// 予約枠を持ったクロージャが起動前に捨てられても（spawn 失敗と同じ）、panic で終わっても枠が返る。
    #[test]
    fn reservations_are_released_on_drop_and_panic() {
        let counter: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
        let reservation = CaptureWorkerReservation::acquire(counter).unwrap();
        let never_run = move || drop(reservation);
        assert_eq!(counter.load(Ordering::Acquire), 1);
        drop(never_run);
        assert_eq!(counter.load(Ordering::Acquire), 0);

        let reservation = CaptureWorkerReservation::acquire(counter).unwrap();
        let panicked = thread::spawn(move || {
            let _held = reservation;
            panic!("capture worker panic");
        })
        .join();
        assert!(panicked.is_err());
        assert_eq!(counter.load(Ordering::Acquire), 0);
    }

    #[test]
    fn queued_pre_overrun_audio_is_returned_before_the_gap_counter() {
        let (mut producer, consumer) = rtrb::RingBuffer::new(4);
        for sample in [1.0, 2.0, 3.0, 4.0] {
            producer.push(sample).unwrap();
        }
        let shared = Arc::new(Shared::default());
        shared.dropped.store(2, Ordering::Relaxed);
        let mut source = MicSource {
            consumer,
            rate: 16_000,
            channels: 1,
            reported_dropped_frames: 0,
            name: "test".into(),
            shared,
            stop: None,
            worker: None,
            loopback: None,
        };
        let mut out = Vec::new();
        assert_eq!(source.read(&mut out, Duration::ZERO), SourceRead::Ok);
        assert_eq!(out, [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(source.dropped_frames(), 2);

        // Data accepted after the overrun is exposed only on the next read.
        producer.push(5.0).unwrap();
        producer.push(6.0).unwrap();
        out.clear();
        assert_eq!(source.read(&mut out, Duration::ZERO), SourceRead::Ok);
        assert_eq!(out, [5.0, 6.0]);
    }

    /// ループバックで何も届かないあいだは、経過時間ぶんを無音で埋める（時間軸を保つ）。届けば埋めない。
    #[test]
    fn silent_loopback_is_filled_with_zeros_up_to_the_wall_clock() {
        let (mut producer, consumer) = rtrb::RingBuffer::new(64);
        let mut source = MicSource {
            consumer,
            rate: 16_000,
            channels: 2,
            reported_dropped_frames: 0,
            name: "loopback".into(),
            shared: Arc::new(Shared::default()),
            stop: None,
            worker: Some(thread::spawn(|| {})),
            loopback: Some(LoopbackClock {
                started: Instant::now().checked_sub(Duration::from_secs(1)).unwrap(),
                emitted_frames: 0,
                last_data: Instant::now(),
                device_frames: 0,
                synthetic_frames: 0,
            }),
        };
        let mut out = Vec::new();
        assert_eq!(source.read(&mut out, Duration::ZERO), SourceRead::Ok);
        // 揺らぎの幅（250 ms）を残した 0.75 秒ぶん（2 ch）以上の無音。すぐ読み直しても埋めない。
        assert!(out.len() >= 24_000, "{}", out.len());
        assert!(out.len() <= 32_000, "壁時計を越えない: {}", out.len());
        assert!(out.iter().all(|&s| s == 0.0));
        let filled = out.len();
        assert_eq!(source.read(&mut out, Duration::ZERO), SourceRead::Ok);
        assert_eq!(out.len(), filled);
        // 届いた音はそのまま返す。
        producer.push(0.5).unwrap();
        producer.push(-0.5).unwrap();
        out.clear();
        assert_eq!(source.read(&mut out, Duration::ZERO), SourceRead::Ok);
        assert_eq!(out, [0.5, -0.5]);
        let clock = source.loopback.as_ref().unwrap();
        assert_eq!(clock.device_frames, 1);
        assert_eq!(clock.synthetic_frames * 2, filled as u64);
        // 止める合図の後は、どれだけ待っても無音で伸ばさない。
        source.shared.stopped.store(true, Ordering::Release);
        source.loopback.as_mut().unwrap().started =
            Instant::now().checked_sub(Duration::from_secs(10)).unwrap();
        out.clear();
        assert_eq!(source.read(&mut out, Duration::ZERO), SourceRead::Ok);
        assert_eq!(out, [] as [f32; 0]);
        source.worker.take().unwrap().join().unwrap();
    }

    /// 片付けが戻らないストリームでも、録音の停止は上限で先へ進む。
    #[test]
    fn stuck_capture_thread_is_left_behind_after_the_limit() {
        let release = Arc::new(AtomicBool::new(false));
        let stuck_release = Arc::clone(&release);
        let stuck = thread::spawn(move || {
            while !stuck_release.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(2));
            }
        });
        let started = Instant::now();
        join_within(stuck, Duration::from_millis(50));
        assert!(started.elapsed() < Duration::from_secs(1));
        // 手放したものは数えられ、終われば片付く（REV5-006）。
        assert!(orphaned_capture_threads() >= 1);
        release.store(true, Ordering::Release);
        let deadline = Instant::now() + Duration::from_secs(2);
        while orphaned_capture_threads() > 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(orphaned_capture_threads(), 0);
        let done = thread::spawn(|| {});
        join_within(done, Duration::from_secs(1));
    }
}
