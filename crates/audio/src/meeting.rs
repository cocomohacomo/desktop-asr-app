//! Web会議の音源: マイクと PC の音を同時に取り、1 つの 2 チャンネルの音源にする（ADR-0011）。
//!
//! 左（ch 1）がマイク、右（ch 2）が PC の音で、どちらも mono・16 kHz にそろえる。2 つのデバイスは
//! 別々の時計で動くので、届いた長さの差を見て時間軸をそろえる。片方を使えなくなっても
//! もう片方で録音を続け、使えないほうは無音で埋めながら裏で開き直す。

use messages::tr;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::AudioError;
use crate::recorder::{Source, SourceNotice, SourceNoticeKind, SourceRead};
use crate::resample::TARGET_RATE;
use crate::source_adapters::Conform;

/// 2 つの音の届いた長さの差をここまで待つ（フレーム）。PC の音は無音のあいだ最大 0.5 秒遅れて届く
/// （`loopback_silence_deficit`）ので、それより長くする。
const SLACK: usize = TARGET_RATE as usize * 6 / 10;

/// 最初の音の遅れをここまでは無視する（届く間隔の揺らぎ）。
const START_JITTER: usize = TARGET_RATE as usize * 3 / 100;

/// 使えなくなった側を開き直す間隔。
const REOPEN_INTERVAL: Duration = Duration::from_millis(500);

type Opened = Result<Box<dyn Source>, AudioError>;

/// 片側の開き方。
pub struct MeetingInput {
    /// 画面の知らせで使う名前（「マイク」など）。
    pub label: &'static str,
    /// 開けなければ録音を始めない（利用者が選んだデバイスのとき）。
    pub required: bool,
    /// 音源を開く。引数は開き直しか（選んだデバイスが無ければ既定のものでよい）。
    pub open: Arc<dyn Fn(bool) -> Opened + Send + Sync>,
}

impl std::fmt::Debug for MeetingInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MeetingInput")
            .field("label", &self.label)
            .field("required", &self.required)
            .finish_non_exhaustive()
    }
}

/// 裏で開き直している側。
struct Reopening {
    cancel: Arc<AtomicBool>,
    opened: mpsc::Receiver<Box<dyn Source>>,
}

impl Drop for Reopening {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

/// 片側の音。
struct Lane {
    input: MeetingInput,
    source: Option<Box<dyn Source>>,
    reopening: Option<Reopening>,
    /// まだ渡していない音（mono・16 kHz）。
    queue: VecDeque<f32>,
    /// 遅れたので先に無音で埋めたフレーム数。遅れていた音が後から届いたら、その分は捨てる。
    filled: usize,
    /// 遅れを無音で埋めてから、まだ何も届いていない。
    stalled: bool,
    /// 遅れを無音で埋めた後に、また届き始めた。
    resumed: bool,
    /// 録音の始まり。最初の音が届いたら、始まりからの位置に置いて外す。
    anchor: Option<Instant>,
    dropped_seen: u64,
    /// まだ知らせていない、欠けて無音で埋めたフレーム数。
    unreported: usize,
    raw: Vec<f32>,
}

fn frames(duration: Duration) -> usize {
    usize::try_from(duration.as_millis() * u128::from(TARGET_RATE) / 1000).unwrap_or(0)
}

#[allow(clippy::cast_precision_loss)] // 表示用
fn seconds(frames: usize) -> f64 {
    frames as f64 / f64::from(TARGET_RATE)
}

impl Lane {
    fn new(input: MeetingInput) -> Self {
        Self {
            input,
            source: None,
            reopening: None,
            queue: VecDeque::new(),
            filled: 0,
            stalled: false,
            resumed: false,
            anchor: None,
            dropped_seen: 0,
            unreported: 0,
            raw: Vec::new(),
        }
    }

    fn install(&mut self, source: Box<dyn Source>) -> Result<(), AudioError> {
        let source = Conform::wrap(source, TARGET_RATE, 1)?;
        self.dropped_seen = source.dropped_frames();
        self.source = Some(source);
        self.reopening = None;
        self.filled = 0;
        self.stalled = false;
        self.resumed = false;
        Ok(())
    }

    /// 届いた分を取り込む。使えなくなったら理由を返す。
    fn poll(&mut self, wait: Duration) -> Option<String> {
        let source = self.source.as_mut()?;
        self.raw.clear();
        let read = source.read(&mut self.raw, wait);
        if !self.raw.is_empty() {
            self.resumed |= std::mem::take(&mut self.stalled);
            if let Some(started) = self.anchor.take() {
                // デバイスが音を届け始めるまでの間を空ける。
                let late = frames(started.elapsed()).saturating_sub(self.raw.len() + self.filled);
                if late > START_JITTER {
                    self.queue.extend(std::iter::repeat_n(0.0, late));
                }
            }
        }
        self.queue.extend(&self.raw);
        // 受け取りが間に合わず捨てられた分は、もう片方とずれないよう、その位置を無音で埋める。
        let dropped = source.dropped_frames();
        let missing = usize::try_from(dropped.saturating_sub(self.dropped_seen)).unwrap_or(0);
        self.dropped_seen = dropped;
        if missing > 0 {
            eprintln!(
                "audio: {}の入力が {missing} フレーム欠けました（無音で埋めます）",
                self.input.label
            );
            self.queue.extend(std::iter::repeat_n(0.0, missing));
            self.unreported += missing;
        }
        let reason = match read {
            SourceRead::Ok => return None,
            SourceRead::Ended => tr!("audioMeeting.poll").to_owned(),
            SourceRead::Failed(reason) => reason,
        };
        if let Some(mut source) = self.source.take() {
            source.stop();
        }
        Some(reason)
    }

    /// 止めた後に残りを読み切る。
    fn drain(&mut self) {
        while self.source.is_some() {
            let before = self.queue.len();
            if self.poll(Duration::ZERO).is_some() || self.queue.len() == before {
                break;
            }
        }
    }

    /// 裏で開き直しを続ける。
    fn reopen(&mut self) {
        let cancel = Arc::new(AtomicBool::new(false));
        let (sender, opened) = mpsc::channel();
        let open = Arc::clone(&self.input.open);
        let stop = Arc::clone(&cancel);
        let label = self.input.label;
        let spawned = thread::Builder::new()
            .name("meeting-reopen".into())
            .spawn(move || {
                loop {
                    thread::sleep(REOPEN_INTERVAL);
                    if stop.load(Ordering::Acquire) {
                        return;
                    }
                    if let Ok(source) = open(true) {
                        // 受け取り手がもう無ければ、ここで閉じる。
                        let _ = sender.send(source);
                        return;
                    }
                }
            });
        if let Err(e) = spawned {
            eprintln!("audio: {label}を開き直すスレッドを起動できません: {e}");
        }
        self.reopening = Some(Reopening { cancel, opened });
    }

    /// 開き直せていれば使い始める。
    fn take_reopened(&mut self) -> Option<SourceNotice> {
        let source = self.reopening.as_ref()?.opened.try_recv().ok()?;
        let name = source.device_name().unwrap_or_default();
        if let Err(e) = self.install(source) {
            eprintln!("audio: 開き直した入力を使えません: {e}");
            self.reopen();
            return None;
        }
        Some(SourceNotice {
            kind: SourceNoticeKind::Restored,
            message: tr!(
                "audioMeeting.takeReopened",
                label = self.input.label,
                name = name
            ),
        })
    }

    fn fill_to(&mut self, len: usize) {
        self.queue.resize(len.max(self.queue.len()), 0.0);
    }
}

/// マイクと PC の音を合わせた 2 チャンネルの音源。
pub struct MeetingSource {
    /// マイク、PC の音の順。
    lanes: [Lane; 2],
    notices: VecDeque<SourceNotice>,
    /// 入力の欠けを知らせた（録音ごとに最初の 1 回だけ）。
    drop_reported: bool,
    stopping: bool,
    name: String,
}

impl std::fmt::Debug for MeetingSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MeetingSource")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl MeetingSource {
    /// 両方を開く。片方だけ開けなければ、もう片方で始めて知らせる（`required` なら始めない）。
    pub fn open(mic: MeetingInput, computer: MeetingInput) -> Result<Self, AudioError> {
        let mut lanes = [Lane::new(mic), Lane::new(computer)];
        let mut opened_at = [None; 2];
        let mut names = Vec::new();
        let mut failures = Vec::new();
        for (lane, at) in lanes.iter_mut().zip(&mut opened_at) {
            let opened = (lane.input.open)(false).and_then(|source| {
                let name = source.device_name();
                lane.install(source).map(|()| name)
            });
            match opened {
                Ok(name) => {
                    *at = Some(Instant::now());
                    names.push(name.unwrap_or_else(|| lane.input.label.to_owned()));
                }
                Err(e) if lane.input.required => return Err(e),
                Err(e) => failures.push(e),
            }
        }
        if let [first, _] = failures.as_slice()
            && names.is_empty()
        {
            return Err(first.clone());
        }
        // 後から開いたほうは、その分だけ遅れて始まっている。
        if let [Some(mic), Some(computer)] = opened_at {
            lanes[1].fill_to(frames(computer.duration_since(mic)));
        }
        lanes[0].anchor = opened_at[0];
        let mut source = Self {
            lanes,
            notices: VecDeque::new(),
            drop_reported: false,
            stopping: false,
            name: tr!("audioMeeting.open", join = names.join(" ＋ ")),
        };
        for i in 0..2 {
            if source.lanes[i].source.is_none() {
                let reason = failures.first().map(ToString::to_string);
                source.lost(i, &reason.unwrap_or_default());
            }
        }
        Ok(source)
    }

    /// 片側を失った: 知らせて、裏で開き直す。
    fn lost(&mut self, index: usize, reason: &str) {
        let other = self.lanes[1 - index].input.label;
        let reason = reason.trim_end_matches('。');
        let lane = &mut self.lanes[index];
        self.notices.push_back(SourceNotice {
            kind: SourceNoticeKind::Lost,
            message: tr!(
                "audioMeeting.lost",
                label = lane.input.label,
                reason = reason,
                other = other
            ),
        });
        lane.reopen();
    }

    /// 入力が欠けていたら、最初の 1 回だけ知らせる。
    fn report_drops(&mut self) {
        for lane in &mut self.lanes {
            let missing = std::mem::take(&mut lane.unreported);
            if missing > 0 && !std::mem::replace(&mut self.drop_reported, true) {
                self.notices.push_back(SourceNotice {
                    kind: SourceNoticeKind::Dropped,
                    message: tr!(
                        "audioMeeting.reportDrops",
                        label = lane.input.label,
                        seconds = format_args!("{:.2}", seconds(missing))
                    ),
                });
            }
        }
    }

    /// 止まっていた側の音が、間を無音で埋めた後にまとめて届いた: 埋めた分だけ捨てて位置を戻す。
    fn discard_late(&mut self, index: usize, limit: usize) {
        let ahead = self.lanes[index]
            .queue
            .len()
            .saturating_sub(self.lanes[1 - index].queue.len());
        let lane = &mut self.lanes[index];
        let excess = lane.filled.min(ahead);
        if excess > limit {
            eprintln!(
                "audio: {}が {:.1} 秒遅れて届いたため、その分を捨てます",
                lane.input.label,
                seconds(excess)
            );
            lane.queue.drain(..excess);
            lane.filled -= excess;
        }
    }

    /// 2 つの長さをそろえ、渡せるフレーム数を返す。
    fn align(&mut self) -> usize {
        for i in 0..2 {
            let limit = if std::mem::take(&mut self.lanes[i].resumed) {
                0
            } else {
                SLACK
            };
            self.discard_late(i, limit);
        }
        let len = [self.lanes[0].queue.len(), self.lanes[1].queue.len()];
        let longest = len[0].max(len[1]);
        let behind = usize::from(len[1] < len[0]);
        let difference = longest - len[behind];
        let lane = &mut self.lanes[behind];
        // 使えない側は待たずに無音で埋める。
        if lane.source.is_some() {
            if difference <= SLACK {
                return len[behind];
            }
            eprintln!(
                "audio: {}が {:.1} 秒遅れているため、無音で埋めます",
                lane.input.label,
                seconds(difference)
            );
            lane.filled += difference;
            lane.stalled = true;
        }
        lane.fill_to(longest);
        longest
    }

    fn emit(&mut self, count: usize, out: &mut Vec<f32>) {
        let [mic, computer] = &mut self.lanes;
        out.reserve(count * 2);
        for (a, b) in mic.queue.drain(..count).zip(computer.queue.drain(..count)) {
            out.extend([a, b]);
        }
    }

    /// 止めた後の残りをすべて渡す。長さはマイクに合わせる（後から止めたほうの余りは捨てる）。
    fn finish(&mut self, out: &mut Vec<f32>) {
        let mic_live = self.lanes[0].source.is_some();
        for lane in &mut self.lanes {
            lane.drain();
        }
        let end = self.lanes[usize::from(!mic_live)].queue.len();
        for lane in &mut self.lanes {
            lane.queue.resize(end, 0.0);
        }
        self.emit(end, out);
    }
}

impl Source for MeetingSource {
    fn sample_rate(&self) -> u32 {
        TARGET_RATE
    }

    fn channels(&self) -> u16 {
        2
    }

    fn device_name(&self) -> Option<String> {
        Some(self.name.clone())
    }

    fn read(&mut self, out: &mut Vec<f32>, wait: Duration) -> SourceRead {
        if self.stopping {
            self.finish(out);
            return SourceRead::Ended;
        }
        let mut wait = wait;
        for i in 0..2 {
            if let Some(notice) = self.lanes[i].take_reopened() {
                self.notices.push_back(notice);
            }
            let live = self.lanes[i].source.is_some();
            if let Some(reason) = self.lanes[i].poll(wait) {
                if self.lanes[1 - i].source.is_none() {
                    // 両方とも使えない: 録音器に任せる（一時停止して開き直す）。
                    let count = self.align();
                    self.emit(count, out);
                    return SourceRead::Failed(reason);
                }
                self.lost(i, &reason);
            }
            // 待つのは片方だけ（もう片方は届いている分を読む）。
            if live {
                wait = Duration::ZERO;
            }
        }
        self.report_drops();
        let count = self.align();
        self.emit(count, out);
        SourceRead::Ok
    }

    fn stop(&mut self) {
        self.stopping = true;
        for lane in &mut self.lanes {
            lane.reopening = None;
            if let Some(source) = &mut lane.source {
                source.stop();
            }
        }
    }

    fn take_notice(&mut self) -> Option<SourceNotice> {
        self.notices.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// 台本どおりに返す音源（1 回の `read` で 1 つ）。
    struct Script(VecDeque<(usize, f32, SourceRead)>);

    impl Source for Script {
        fn sample_rate(&self) -> u32 {
            TARGET_RATE
        }
        fn channels(&self) -> u16 {
            1
        }
        fn read(&mut self, out: &mut Vec<f32>, _: Duration) -> SourceRead {
            match self.0.pop_front() {
                Some((n, value, read)) => {
                    out.extend(std::iter::repeat_n(value, n));
                    read
                }
                None => SourceRead::Ok,
            }
        }
        fn stop(&mut self) {}
    }

    fn input(
        label: &'static str,
        scripts: Vec<Option<Vec<(usize, f32, SourceRead)>>>,
    ) -> MeetingInput {
        let scripts = Mutex::new(VecDeque::from(scripts));
        MeetingInput {
            label,
            required: false,
            open: Arc::new(
                move |_| match scripts.lock().unwrap().pop_front().flatten() {
                    Some(script) => Ok(Box::new(Script(script.into())) as Box<dyn Source>),
                    None => Err(AudioError::Device("ありません".into())),
                },
            ),
        }
    }

    fn ok(n: usize, value: f32) -> (usize, f32, SourceRead) {
        (n, value, SourceRead::Ok)
    }

    fn read(source: &mut MeetingSource) -> Vec<f32> {
        let mut out = Vec::new();
        assert_eq!(source.read(&mut out, Duration::ZERO), SourceRead::Ok);
        out
    }

    /// チャンネルごとに 0 でないフレーム数。
    fn sounding(out: &[f32], channel: usize) -> usize {
        out.chunks_exact(2).filter(|f| f[channel] != 0.0).count()
    }

    #[test]
    fn マイクを左_pc_の音を右に_そろった分だけ渡す() {
        let mut source = MeetingSource::open(
            input("マイク", vec![Some(vec![ok(100, 0.5), ok(100, 0.5)])]),
            input("PC の音", vec![Some(vec![ok(60, 0.25), ok(140, 0.25)])]),
        )
        .unwrap();
        assert_eq!((source.sample_rate(), source.channels()), (16_000, 2));
        // 開いた時刻の差の無音は、ほぼ同時に開いたので無い。
        let first = read(&mut source);
        assert_eq!(first.len() / 2, 60);
        assert_eq!(first[..2], [0.5, 0.25]);
        assert_eq!(read(&mut source).len() / 2, 140);
        assert!(source.take_notice().is_none());
    }

    #[test]
    fn 遅れすぎたら無音で埋め_後から届いた分は捨てて時間軸を保つ() {
        let stalled = SLACK + 100;
        let mut source = MeetingSource::open(
            input(
                "マイク",
                vec![Some(vec![ok(stalled, 0.5), ok(10, 0.5), ok(100, 0.5)])],
            ),
            input(
                "PC の音",
                vec![Some(vec![
                    ok(0, 0.0),
                    ok(stalled + 10, 0.25),
                    ok(100, 0.25),
                ])],
            ),
        )
        .unwrap();
        let first = read(&mut source);
        assert_eq!(first.len() / 2, stalled);
        assert_eq!(sounding(&first, 1), 0);
        let second = read(&mut source);
        assert_eq!(second.len() / 2, 10);
        assert_eq!(sounding(&second, 1), 10);
        assert_eq!(read(&mut source).len() / 2, 100);
    }

    #[test]
    fn 片方を失ってももう片方で続け_開き直したら戻す() {
        let mut source = MeetingSource::open(
            input(
                "マイク",
                vec![Some((0..2_000).map(|_| ok(16, 0.5)).collect())],
            ),
            input(
                "PC の音",
                vec![
                    Some(vec![(16, 0.25, SourceRead::Failed("外れた".into()))]),
                    None,
                    Some((0..2_000).map(|_| ok(16, 0.25)).collect()),
                ],
            ),
        )
        .unwrap();
        assert_eq!(sounding(&read(&mut source), 1), 16);
        let notice = source.take_notice().unwrap();
        assert_eq!(notice.kind, SourceNoticeKind::Lost);
        assert!(
            notice.message.contains("マイクだけで録音を続け"),
            "{}",
            notice.message
        );
        let next = read(&mut source);
        assert_eq!(
            (next.len() / 2, sounding(&next, 0), sounding(&next, 1)),
            (16, 16, 0)
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        let restored = loop {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
            let out = read(&mut source);
            if let Some(notice) = source.take_notice() {
                assert_eq!(sounding(&out, 1), 16);
                break notice;
            }
        };
        assert_eq!(restored.kind, SourceNoticeKind::Restored);
    }

    #[test]
    fn 片方だけでも始め_両方無いか選んだデバイスが無ければ始めない() {
        let mic = || input("マイク", vec![Some(vec![ok(16, 0.5)])]);
        let mut source = MeetingSource::open(mic(), input("PC の音", vec![None])).unwrap();
        assert_eq!(source.take_notice().unwrap().kind, SourceNoticeKind::Lost);
        assert_eq!(read(&mut source), [0.5, 0.0].repeat(16));
        assert!(
            MeetingSource::open(input("マイク", vec![None]), input("PC の音", vec![None])).is_err()
        );
        let chosen = MeetingInput {
            required: true,
            ..input("PC の音", vec![None])
        };
        assert!(MeetingSource::open(mic(), chosen).is_err());
    }

    /// 読むたびに 10 フレームを届け、さらに 5 フレームを捨てる音源。
    struct Lossy(u64);

    impl Source for Lossy {
        fn sample_rate(&self) -> u32 {
            TARGET_RATE
        }
        fn channels(&self) -> u16 {
            1
        }
        fn read(&mut self, out: &mut Vec<f32>, _: Duration) -> SourceRead {
            out.extend([0.5; 10]);
            self.0 += 5;
            SourceRead::Ok
        }
        fn dropped_frames(&self) -> u64 {
            self.0
        }
        fn stop(&mut self) {}
    }

    #[test]
    fn 欠けた分は無音で埋め_最初の_1_回だけ知らせる() {
        let lossy = MeetingInput {
            label: "マイク",
            required: false,
            open: Arc::new(|_| Ok(Box::new(Lossy(0)) as Box<dyn Source>)),
        };
        let computer = input("PC の音", vec![Some(vec![ok(15, 0.25), ok(15, 0.25)])]);
        let mut source = MeetingSource::open(lossy, computer).unwrap();
        let out = read(&mut source);
        assert_eq!((out.len() / 2, sounding(&out, 0)), (15, 10));
        let notice = source.take_notice().unwrap();
        assert_eq!(notice.kind, SourceNoticeKind::Dropped);
        assert!(
            notice.message.contains("マイクの入力"),
            "{}",
            notice.message
        );
        read(&mut source);
        assert!(source.take_notice().is_none());
    }

    #[test]
    fn 両方を失ったら失敗として返す() {
        let gone = || vec![Some(vec![(16, 0.5, SourceRead::Failed("外れた".into()))])];
        let mut source =
            MeetingSource::open(input("マイク", gone()), input("PC の音", gone())).unwrap();
        let mut out = Vec::new();
        assert_eq!(
            source.read(&mut out, Duration::ZERO),
            SourceRead::Failed("外れた".into())
        );
        assert_eq!(out.len() / 2, 16);
    }

    #[test]
    fn 止めた後はマイクの長さまで渡して終わる() {
        let mut source = MeetingSource::open(
            input("マイク", vec![Some(vec![ok(50, 0.5), ok(30, 0.5)])]),
            input("PC の音", vec![Some(vec![ok(10, 0.25), ok(20, 0.25)])]),
        )
        .unwrap();
        source.stop();
        let mut out = Vec::new();
        assert_eq!(source.read(&mut out, Duration::ZERO), SourceRead::Ended);
        assert_eq!(out.len() / 2, 80);
        assert_eq!(sounding(&out, 1), 30);
    }
}
