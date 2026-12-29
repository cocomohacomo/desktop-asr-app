//! Web会議の音声から、もう片方の声の回り込みを取り除く（認識に渡す音だけ。録音はそのまま残す）。
//!
//! スピーカーで聞くと相手の声がマイクにも入り、同じ発言が両方のチャンネルから文字になる。ライブラリにも
//! 回り込みの除去はあるが、0.1 秒ほどより遅れて届く声（Bluetooth のスピーカーなど）は消えない。
//! ここでは遅れを測ってから、その位置で適応フィルターをかけ、残りを抑える。自分の声が会議の音に
//! 遅れて返ってくる場合のために、反対の向きにも同じ処理をする（ADR-0011 §5）。
//!
//! 出力は入力と同じ長さ・同じ時刻。

use std::collections::VecDeque;
use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

const RATE: usize = 16_000;
const N: usize = 512;
const HOP: usize = 128;
const BINS: usize = N / 2 + 1;
/// 適応フィルターの長さ（区切りの数。約 0.26 秒の響きまで）。
const TAPS: usize = 32;
/// 見つけた遅れより前から消す区切りの数（響きの始まりと、2 つの音の位置の誤差のため）。
const PRE: usize = 4;
/// 遅れを測る窓と、測る遅れの上限（サンプル）。
const SEARCH: usize = 32_768;
const MAX_LAG: usize = SEARCH / 2;
/// 反対の向きの遅れと取り違えないよう、この分だけ前も測る（サンプル）。
const BEFORE: isize = 1_600;
/// 本当の遅れが範囲の外にないか、ここまで前を見る（サンプル）。自分の声が会議を通って戻ると、
/// マイクから見た遅れはこの辺りまで負になる。
const OUTSIDE: isize = 12_000;
/// 遅れを測る間隔（区切りの数。0.25 秒）。
const SEARCH_EVERY: usize = 32;
/// 遅れを測る帯域（200〜4000 Hz）。
const SEARCH_BAND: std::ops::Range<usize> = SEARCH / 80..SEARCH / 4;
/// 覚えておく過去の区切りの数。
const HISTORY: usize = MAX_LAG / HOP + TAPS + PRE + AHEAD;
/// 相手の声が聞こえ始めてから、遅れが分かるまで認識に渡すのを待つ上限（区切りの数。4 秒）。
const HOLD: usize = 4 * RATE / HOP;
/// 自分の声かを見る区切りの数（約 0.06 秒）と、そのうち声とみなすのに要る数。出力はこの分だけ待つ。
const AHEAD: usize = 8;
const OWN_HOPS: usize = 4;
/// 出力の遅れ（窓と先読みの分のサンプル数）。
const DELAY: usize = N - HOP + (PRE + 2 * AHEAD) * HOP;
/// 自分の声の後、開けておく時間（区切りの数。約 0.15 秒）。
const HANG: usize = 19;
/// 声があるとみなす、1 サンプルあたりの大きさ（-60 dBFS）。
const ACTIVE: f32 = 1e-6;
/// 残りがこの割合（-10 dB）より小さければ、回り込みだけとみなして無音にする。
const OWN_SHARE: f32 = 0.1;
/// 学習の歩幅と、回り込みより大きい音（自分の声）が重なっているときの、その下限の割合。
const STEP: f32 = 0.4;
const MIN_STEP: f32 = 0.02;
/// 残りがこの割合（-7 dB）より小さくなったら、フィルターは回り込みを学べている。
const LEARNED: f32 = 0.2;
/// 自分の声の戻りを探すのに要る、自分の声の区切りの数（0.4 秒）。消し残りの短い音で取り違えない。
const OWN_VOICE_HOPS: usize = 50;

type Spectrum = Vec<Complex32>;

/// 1 つの向き（もう片方の声が、このチャンネルに回り込む）の状態。
struct Path {
    /// 探す遅れの範囲（サンプル。負は、2 つの音の位置の誤差）。
    lags: std::ops::Range<isize>,
    /// 平滑した相互スペクトル。
    cross: Spectrum,
    /// 前に測った遅れ。続けて同じなら採る。
    candidate: Option<isize>,
    lag: Option<isize>,
    /// 使うフィルターと、いつも学習するフィルター。学習中のほうがよくなったら写す（自分の声と
    /// 重なったときに乱れた学習を使わない）。
    front: Spectrum,
    back: Spectrum,
    /// 使うフィルターが回り込みを学べた。以後は、自分の声が重なる間の学習を控える。
    learned: bool,
    /// 平滑した大きさ: 入力、使うフィルターの残り、学習中のフィルターの残り。
    levels: [f32; 3],
    /// 周波数ごとの、消した分と残りの平滑した大きさ、消した分に対する消し残りの割合。
    removed: Vec<f32>,
    remaining: Vec<f32>,
    leakage: Vec<f32>,
    /// 消した分の大きさの包絡。響きの尾で、自分の声と取り違えないよう、ゆっくり下げる。
    envelope: f32,
    /// 決めるのを待っている区切りと、それぞれに自分の声があったか（古い順）。
    waiting: VecDeque<(Spectrum, bool)>,
    hang: usize,
    gain: f32,
}

impl Path {
    fn new(lags: std::ops::Range<isize>) -> Self {
        let zeros = || vec![Complex32::ZERO; TAPS * BINS];
        Self {
            lags,
            cross: vec![Complex32::ZERO; SEARCH / 2 + 1],
            candidate: None,
            lag: None,
            front: zeros(),
            back: zeros(),
            learned: false,
            levels: [0.0; 3],
            removed: vec![0.0; BINS],
            remaining: vec![0.0; BINS],
            leakage: vec![0.5; BINS],
            envelope: 0.0,
            waiting: std::iter::repeat_n((vec![Complex32::ZERO; BINS], true), AHEAD).collect(),
            hang: 0,
            gain: 1.0,
        }
    }

    /// 相関から遅れを決める。続けて同じなら採る。
    fn locate(&mut self, correlation: &[f32]) {
        let found = peak(correlation, &self.lags);
        let agreed =
            matches!((found, self.candidate), (Some(a), Some(b)) if a.abs_diff(b) <= HOP / 2);
        self.candidate = found;
        let (true, Some(found)) = (agreed, found) else {
            return;
        };
        let Some(lag) = self.lag else {
            self.lag = Some(found);
            return;
        };
        // 声の高さの周期で少しずれた所が高くなることがあるので、今の遅れでも十分高ければ変えない。
        if around(correlation, lag) > around(correlation, found) * 0.5 {
            return;
        }
        self.lag = Some(found);
        let moved = hops(found).abs_diff(hops(lag));
        if moved < TAPS / 2 {
            // 少しずつずれてきた: 学習した分をずらして使う。
            for filter in [&mut self.front, &mut self.back] {
                if hops(found) > hops(lag) {
                    filter.drain(..moved * BINS);
                    filter.resize(TAPS * BINS, Complex32::ZERO);
                } else {
                    filter.truncate((TAPS - moved) * BINS);
                    filter.splice(0..0, std::iter::repeat_n(Complex32::ZERO, moved * BINS));
                }
            }
        } else {
            self.front.fill(Complex32::ZERO);
            self.back.fill(Complex32::ZERO);
            self.leakage.fill(0.5);
            self.learned = false;
        }
    }

    /// `target` から、`reference`（新しい順の区切り）の回り込みを消す。`ahead` は、`reference` が
    /// `target` より先の区切りまであるときのその数。
    /// 自分の声が残っていれば `true`。
    fn remove(
        &mut self,
        target: &mut [Complex32],
        reference: &VecDeque<Spectrum>,
        ahead: usize,
    ) -> bool {
        let Some(lag) = self.lag else { return true };
        let start = (hops(lag) + ahead).saturating_sub(PRE);
        let taps = || reference.iter().skip(start).take(TAPS);
        let mut power = vec![1e-3f32; BINS];
        let mut estimate = [vec![Complex32::ZERO; BINS], vec![Complex32::ZERO; BINS]];
        for (x, (front, back)) in taps().zip(
            self.front
                .chunks_exact(BINS)
                .zip(self.back.chunks_exact(BINS)),
        ) {
            for b in 0..BINS {
                power[b] += x[b].norm_sqr();
                estimate[0][b] += front[b] * x[b];
                estimate[1][b] += back[b] * x[b];
            }
        }
        let [removed, learning] = estimate;
        let error: Spectrum = target.iter().zip(&learning).map(|(y, d)| y - d).collect();
        #[allow(clippy::cast_precision_loss)]
        let active = power.iter().sum::<f32>() > ACTIVE * (N * BINS / 2 * TAPS) as f32 * 0.1;
        if active {
            // 引いた分より残りが大きい高さは、自分の声が重なっている。そのまま学ぶとフィルターが乱れ、
            // 次に相手が話したときに消し残る。
            let step: Vec<f32> = self
                .removed
                .iter()
                .zip(&self.remaining)
                .map(|(removed, remaining)| {
                    if self.learned {
                        STEP * (removed / remaining.max(1e-9)).clamp(MIN_STEP, 1.0)
                    } else {
                        STEP
                    }
                })
                .collect();
            for (x, back) in taps().zip(self.back.chunks_exact_mut(BINS)) {
                for b in 0..BINS {
                    back[b] += error[b] * x[b].conj() * (step[b] / power[b]);
                }
            }
        }
        let sum = |values: &mut dyn Iterator<Item = f32>| values.sum::<f32>();
        let now = [
            sum(&mut target.iter().map(Complex32::norm_sqr)),
            sum(&mut target.iter().zip(&removed).map(|(y, d)| (y - d).norm_sqr())),
            sum(&mut error.iter().map(Complex32::norm_sqr)),
        ];
        for (level, now) in self.levels.iter_mut().zip(now) {
            *level += (now - *level) * 0.08;
        }
        let [input, front, back] = self.levels;
        if active && back < front * 0.9 && back < input * 0.9 {
            self.front.copy_from_slice(&self.back);
            self.levels[1] = back;
        } else if back > input * 1.5 {
            self.back.copy_from_slice(&self.front);
            self.levels[2] = front;
        }
        self.learned |= active && front < input * LEARNED;
        if front > input * 1.1 {
            // かえって大きくなっている。学習し直すまで何もしない。
            self.front.fill(Complex32::ZERO);
            self.learned = false;
            return true;
        }
        self.suppress(target, &removed, now[0])
    }

    /// 回り込みの消し残りを抑える。自分の声が残っていれば `true`。
    fn suppress(&mut self, target: &mut [Complex32], removed: &[Complex32], input: f32) -> bool {
        let mut own = 0.0;
        let total: f32 = removed.iter().map(Complex32::norm_sqr).sum();
        self.envelope = total.max(self.envelope * 0.9);
        for b in 0..BINS {
            let rest = target[b] - removed[b];
            self.removed[b] += (removed[b].norm_sqr() - self.removed[b]) * 0.4;
            self.remaining[b] += (rest.norm_sqr() - self.remaining[b]) * 0.4;
            let (removed, remaining) = (self.removed[b], self.remaining[b]);
            if removed > 1e-4 {
                // 回り込みだけの所の割合を覚える（自分の声が重なると大きくなるので、小さいほうに寄せる）。
                let step = if remaining < removed * self.leakage[b] {
                    0.97
                } else {
                    1.01
                };
                self.leakage[b] = (self.leakage[b] * step).clamp(0.12, 2.0);
            }
            let echo = 3.0 * self.leakage[b] * removed;
            let gain = (1.0 - echo / remaining.max(1e-9)).max(0.05);
            target[b] = rest * gain;
            own += target[b].norm_sqr();
        }
        own > input.max(self.envelope) * OWN_SHARE
    }

    /// 区切りを受け取り、`AHEAD` 個前の区切りを返す。その前後に自分の声が無ければ無音にする。
    fn gate(&mut self, spectrum: Spectrum, own: bool) -> Spectrum {
        self.waiting.push_back((spectrum, own));
        if self.waiting.iter().filter(|(_, own)| *own).count() >= OWN_HOPS {
            self.hang = HANG + AHEAD;
        } else {
            self.hang = self.hang.saturating_sub(1);
        }
        let goal = if self.hang > 0 { 1.0 } else { 0.0 };
        self.gain += (goal - self.gain).clamp(-0.25, 0.5);
        let (mut spectrum, _) = self.waiting.pop_front().unwrap_or_default();
        for value in &mut spectrum {
            *value *= self.gain;
        }
        spectrum
    }
}

/// 窓をかけて周波数に分け、戻すための状態。
#[derive(Clone)]
struct Frames {
    /// チャンネルごとの直近 `N` サンプル。
    input: [Vec<f32>; 2],
    /// 過去の区切り（新しい順）。
    history: [VecDeque<Spectrum>; 2],
    /// 相手の声を消した後のマイクの、過去の区切り（新しい順）。
    cleaned: VecDeque<Spectrum>,
    /// PC の音の直近。先頭の 1 区切りが、今の出力と同じ時刻。
    late: Vec<f32>,
    overlap: [Vec<f32>; 2],
}

type Hop = [Vec<f32>; 2];

/// 2 チャンネルの音声から、互いの回り込みを取り除く。
pub struct EchoRemover {
    fft: Arc<dyn RealToComplex<f32>>,
    ifft: Arc<dyn ComplexToReal<f32>>,
    search_fft: Arc<dyn RealToComplex<f32>>,
    search_ifft: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
    /// 区切りに満たない入力（インターリーブ）。
    pending: Vec<f32>,
    /// チャンネルごとの直近 `SEARCH` サンプル。
    recent: [Vec<f32>; 2],
    /// 相手の声を消した後のマイクと、同じ時刻の PC の音の、直近 `SEARCH` サンプル。自分の声が PC の
    /// 音に返る遅れは、これで測る（マイクに入った相手の声を、返ってきた声と取り違えない）。
    recent_cleaned: [Vec<f32>; 2],
    /// `paths[c]` は、もう片方の声を `c` から消す。
    paths: [Path; 2],
    frames: Frames,
    /// 受け取った区切りと、処理した区切りの数。
    hops: usize,
    rendered: usize,
    /// 遅れが分かるまで待たせている入力。
    held: Vec<Hop>,
    /// 待つ必要がまだあるか（1 度だけ待つ）。
    waiting: bool,
    /// まだ捨てる出力のフレーム数（窓と先読みの分）。
    skip: usize,
    received: usize,
    delivered: usize,
}

impl std::fmt::Debug for EchoRemover {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EchoRemover")
            .field("lags", &self.lags())
            .finish_non_exhaustive()
    }
}

impl Default for EchoRemover {
    fn default() -> Self {
        Self::new()
    }
}

impl EchoRemover {
    /// 左がマイク、右が PC の音の 16 kHz・2 チャンネル用。
    pub fn new() -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        #[allow(clippy::cast_precision_loss)]
        let window = (0..N)
            .map(|i| (std::f32::consts::PI * i as f32 / N as f32).sin())
            .collect();
        let past = || std::iter::repeat_n(vec![Complex32::ZERO; BINS], HISTORY).collect();
        let max = isize::try_from(MAX_LAG).unwrap_or(isize::MAX);
        Self {
            fft: planner.plan_fft_forward(N),
            ifft: planner.plan_fft_inverse(N),
            search_fft: planner.plan_fft_forward(SEARCH),
            search_ifft: planner.plan_fft_inverse(SEARCH),
            window,
            pending: Vec::new(),
            recent: [vec![0.0; SEARCH], vec![0.0; SEARCH]],
            recent_cleaned: [vec![0.0; SEARCH], vec![0.0; SEARCH]],
            // 相手の声は、鳴ってからマイクに届く（位置の誤差で少し前になることがある）。自分の声は、
            // 会議を通って戻る分だけ遅れて PC の音に入る。
            paths: [Path::new(-320..max), Path::new(400..max)],
            frames: Frames {
                input: [vec![0.0; N], vec![0.0; N]],
                history: [past(), past()],
                cleaned: past(),
                late: vec![0.0; DELAY + HOP],
                overlap: [vec![0.0; N], vec![0.0; N]],
            },
            hops: 0,
            rendered: 0,
            held: Vec::new(),
            waiting: true,
            skip: DELAY,
            received: 0,
            delivered: 0,
        }
    }

    /// 見つけた遅れ（サンプル）: 相手の声がマイクに入るまで、自分の声が PC の音に入るまで。
    pub fn lags(&self) -> [Option<isize>; 2] {
        [self.paths[0].lag, self.paths[1].lag]
    }

    /// 2 チャンネルのインターリーブを渡し、用意のできた分を `out` に足す。
    pub fn process(&mut self, interleaved: &[f32], out: &mut Vec<f32>) {
        self.received += interleaved.len() / 2;
        // 壊れた値が 1 つでも入ると、学習した結果が終わりまで壊れたままになる。
        let finite = |x: &f32| if x.is_finite() { *x } else { 0.0 };
        self.pending.extend(interleaved.iter().map(finite));
        let mut pending = std::mem::take(&mut self.pending);
        let whole = pending.len() / (2 * HOP) * (2 * HOP);
        for hop in pending[..whole].chunks_exact(2 * HOP) {
            let hop = [0, 1].map(|c| hop.iter().skip(c).step_by(2).copied().collect::<Vec<_>>());
            self.push(hop, out);
        }
        pending.drain(..whole);
        self.pending = pending;
    }

    /// 残りを出し切る（渡した長さと同じになる）。
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        self.release(out);
        let start = out.len() / 2;
        let left = self.received - self.delivered;
        let received = self.received;
        while out.len() / 2 - start < left {
            self.process(&[0.0; 2 * HOP], out);
            self.release(out);
        }
        out.truncate((start + left) * 2);
        self.received = received;
        self.delivered = received;
    }

    fn push(&mut self, hop: Hop, out: &mut Vec<f32>) {
        for (recent, new) in self.recent.iter_mut().zip(&hop) {
            shift_in(recent, new);
        }
        self.hops += 1;
        if self.hops % SEARCH_EVERY == 0 {
            self.search(0);
        }
        if self.waiting {
            let heard = !self.held.is_empty() || power(&hop[1]) > ACTIVE;
            if heard {
                self.held.push(hop);
                if self.paths[0].lag.is_some() || self.held.len() >= HOLD {
                    self.release(out);
                }
                return;
            }
        }
        self.render(&hop, Some(out));
    }

    /// 待たせていた分を渡す。遅れが分かっていれば、1 度通して学習してから。
    fn release(&mut self, out: &mut Vec<f32>) {
        let held = std::mem::take(&mut self.held);
        if held.is_empty() {
            return;
        }
        self.waiting = false;
        let before = (self.frames.clone(), self.recent_cleaned.clone());
        // 学習だけの回の終わりの音が、渡す回の始まりに混ざらないよう、待たせている分も戻す。
        let gates = [0, 1].map(|c| {
            let path = &self.paths[c];
            (path.waiting.clone(), path.hang, path.gain)
        });
        for hop in &held {
            self.render(hop, None);
        }
        (self.frames, self.recent_cleaned) = before;
        for (path, gate) in self.paths.iter_mut().zip(gates) {
            (path.waiting, path.hang, path.gain) = gate;
        }
        for hop in &held {
            self.render(hop, Some(out));
        }
    }

    /// 1 区切りを処理する。`out` が無ければ学習だけ。
    fn render(&mut self, hop: &Hop, out: Option<&mut Vec<f32>>) {
        shift_in(&mut self.frames.late, &hop[1]);
        for c in 0..2 {
            let input = &mut self.frames.input[c];
            shift_in(input, &hop[c]);
            let mut windowed: Vec<f32> =
                input.iter().zip(&self.window).map(|(x, w)| x * w).collect();
            let history = &mut self.frames.history[c];
            let mut spectrum = history.pop_back().unwrap_or_default();
            spectrum.resize(BINS, Complex32::ZERO);
            // 長さは決まっているので失敗しない。
            let _ = self.fft.process(&mut windowed, &mut spectrum);
            history.push_front(spectrum);
        }
        let mut ready: [Vec<f32>; 2] = Default::default();
        for c in 0..2 {
            let mut spectrum = if c == 0 {
                let mut spectrum = self.frames.history[0][PRE].clone();
                let own = self.paths[0].remove(&mut spectrum, &self.frames.history[1], PRE);
                let cleaned = self.paths[0].gate(spectrum, own);
                self.frames.cleaned.pop_back();
                self.frames.cleaned.push_front(cleaned);
                // PC の音も同じだけ待つので、その分だけ前のものを出す。
                self.frames.cleaned[AHEAD].clone()
            } else {
                let mut spectrum = self.frames.history[1][PRE + AHEAD].clone();
                let own = self.paths[1].remove(&mut spectrum, &self.frames.cleaned, 0);
                self.paths[1].gate(spectrum, own)
            };
            spectrum[0].im = 0.0;
            spectrum[BINS - 1].im = 0.0;
            let mut time = vec![0.0; N];
            let _ = self.ifft.process(&mut spectrum, &mut time);
            let overlap = &mut self.frames.overlap[c];
            // 窓の 2 乗の重なりは N / (2 * HOP) 倍、逆変換は N 倍になる。
            #[allow(clippy::cast_precision_loss)]
            let scale = 1.0 / (N * (N / (2 * HOP))) as f32;
            for ((sum, x), w) in overlap.iter_mut().zip(&time).zip(&self.window) {
                *sum += x * w * scale;
            }
            ready[c] = overlap[..HOP].to_vec();
            overlap.copy_within(HOP.., 0);
            overlap[N - HOP..].fill(0.0);
        }
        shift_in(&mut self.recent_cleaned[0], &ready[0]);
        shift_in(&mut self.recent_cleaned[1], &self.frames.late[..HOP]);
        self.rendered += 1;
        if self.rendered % SEARCH_EVERY == 0 {
            self.search(1);
        }
        if let Some(out) = out {
            let skip = self.skip.min(HOP);
            self.skip -= skip;
            for i in skip..HOP {
                out.extend([ready[0][i], ready[1][i]]);
            }
            self.delivered += HOP - skip;
        }
    }

    /// `c` に回り込む声の遅れを測る（音の位相だけの相互相関）。
    fn search(&mut self, c: usize) {
        let recent = if c == 0 {
            &self.recent
        } else {
            &self.recent_cleaned
        };
        let path = &mut self.paths[c];
        let margin = BEFORE.unsigned_abs();
        let span = SEARCH - MAX_LAG - margin..SEARCH - margin;
        if power(&recent[1 - c]) < ACTIVE || power(&recent[c][span.clone()]) < ACTIVE * 0.01 {
            return;
        }
        let voiced = |samples: &[f32]| samples.chunks(HOP).filter(|h| power(h) > ACTIVE).count();
        if c == 1 && voiced(&recent[0]) < OWN_VOICE_HOPS {
            return;
        }
        let transform = |mut samples: Vec<f32>| {
            let mut spectrum = self.search_fft.make_output_vec();
            let _ = self.search_fft.process(&mut samples, &mut spectrum);
            spectrum
        };
        let reference = transform(recent[1 - c].clone());
        let mut target = vec![0.0; SEARCH];
        target[span.clone()].copy_from_slice(&recent[c][span]);
        let target = transform(target);
        for b in SEARCH_BAND {
            let cross = target[b] * reference[b].conj();
            path.cross[b] = path.cross[b] * 0.7 + cross / (cross.norm() + 1e-9);
        }
        let mut correlation = self.search_ifft.make_output_vec();
        let _ = self
            .search_ifft
            .process(&mut path.cross.clone(), &mut correlation);
        path.locate(&correlation);
    }
}

/// 古い分を捨てて、新しい分を後ろに足す。
fn shift_in(buffer: &mut [f32], new: &[f32]) {
    buffer.copy_within(new.len().., 0);
    let start = buffer.len() - new.len();
    buffer[start..].copy_from_slice(new);
}

/// 1 サンプルあたりの大きさ。
#[allow(clippy::cast_precision_loss)]
fn power(samples: &[f32]) -> f32 {
    samples.iter().map(|x| x * x).sum::<f32>() / samples.len().max(1) as f32
}

/// 遅れを、フィルターを始める過去の区切りの数にする。
fn hops(lag: isize) -> usize {
    usize::try_from(lag).unwrap_or(0) / HOP
}

/// `lag` の相関（負の遅れは後ろから数える）。
fn at(correlation: &[f32], lag: isize) -> f32 {
    let size = isize::try_from(correlation.len()).unwrap_or(isize::MAX);
    correlation[lag.rem_euclid(size).unsigned_abs()].abs()
}

/// `lag` の近く（1 ms）でいちばん大きい相関。
fn around(correlation: &[f32], lag: isize) -> f32 {
    (lag - 16..=lag + 16)
        .map(|lag| at(correlation, lag))
        .fold(0.0, f32::max)
}

/// 相関がばらつきの何倍なら回り込みとみなすか。
const CLEAR: f32 = 8.0;

/// 相関が飛び抜けて大きい遅れ（無ければ `None`）。
#[allow(clippy::cast_precision_loss)]
fn peak(correlation: &[f32], lags: &std::ops::Range<isize>) -> Option<isize> {
    // 範囲の外にもっと大きい所があれば、そちらが本当の遅れ（反対の向きの回り込み）で、範囲の中は
    // 声の高さの周期によるもの。
    let (best, value) = (-OUTSIDE..lags.end)
        .map(|lag| (lag, at(correlation, lag)))
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let spread = (lags
        .clone()
        .map(|lag| at(correlation, lag).powi(2))
        .sum::<f32>()
        / (lags.end + BEFORE) as f32)
        .sqrt();
    (value > spread * CLEAR && lags.contains(&best)).then_some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 声のように切れ目があり、広い高さに散った音（`seed` ごとに別の音）。
    #[allow(clippy::cast_precision_loss)]
    fn voice(seed: u32, seconds: usize) -> Vec<f32> {
        let mut state = seed;
        let mut low = 0.0;
        (0..seconds * RATE)
            .map(|i| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (state >> 8) as f32 / 8_388_608.0 - 1.0;
                low += (noise - low) * 0.3;
                // 0.2 秒ごとの音節。
                let syllable = (std::f32::consts::PI * (i % 3_200) as f32 / 3_200.0).sin();
                low * syllable * 0.3
            })
            .collect()
    }

    fn at_time(x: &[f32], i: usize, delay: usize) -> f32 {
        i.checked_sub(delay)
            .and_then(|i| x.get(i))
            .copied()
            .unwrap_or(0.0)
    }

    fn run(input: &[f32]) -> Vec<f32> {
        let mut echo = EchoRemover::new();
        let mut out = Vec::new();
        // 録音から届く長さは区切りに合わない。
        for piece in input.chunks(2 * 333) {
            echo.process(piece, &mut out);
        }
        echo.finish(&mut out);
        out
    }

    #[allow(clippy::cast_precision_loss)]
    fn level(x: &[f32], channel: usize, seconds: std::ops::Range<usize>) -> f32 {
        let x: Vec<f32> = x[2 * seconds.start * RATE..2 * seconds.end * RATE]
            .iter()
            .skip(channel)
            .step_by(2)
            .copied()
            .collect();
        10.0 * (power(&x) + 1e-12).log10()
    }

    /// 相手だけが話す間は無音に、自分の声と PC の音はそのまま、長さも位置も変えない。
    #[test]
    fn far_voice_is_removed_from_the_microphone_and_own_voice_is_kept() {
        let (far, own) = (voice(1, 12), voice(2, 4));
        for delay in [80, 4_800] {
            let input: Vec<f32> = (0..16 * RATE)
                .flat_map(|i| {
                    let mine = at_time(&own, i, 12 * RATE);
                    [mine + 0.4 * at_time(&far, i, delay), at_time(&far, i, 0)]
                })
                .collect();
            let out = run(&input);
            assert_eq!(out.len(), input.len());
            assert!(level(&input, 0, 1..11) > -45.0);
            assert!(
                level(&out, 0, 1..11) < -80.0,
                "{delay}: {}",
                level(&out, 0, 1..11)
            );
            for i in (13 * RATE..15 * RATE).step_by(97) {
                assert!((out[2 * i] - input[2 * i]).abs() < 0.01, "{delay} {i}");
            }
            for i in (RATE..11 * RATE).step_by(97) {
                assert!(
                    (out[2 * i + 1] - input[2 * i + 1]).abs() < 1e-3,
                    "{delay} {i}"
                );
            }
        }
    }

    /// 自分の声が会議を通って PC の音に戻っても、相手の側に残さない。
    #[test]
    fn own_voice_returning_through_the_meeting_is_removed() {
        let own = voice(3, 12);
        let input: Vec<f32> = (0..13 * RATE)
            .flat_map(|i| [at_time(&own, i, 0), 0.3 * at_time(&own, i, 6_400)])
            .collect();
        let out = run(&input);
        assert!(level(&out, 1, 6..12) < -70.0, "{}", level(&out, 1, 6..12));
        assert!((level(&out, 0, 1..12) - level(&input, 0, 1..12)).abs() < 1.0);
    }

    /// 自分が大きく話して相手と重なった後も、相手だけの間のマイクに声を残さない（学習を乱さない）。
    #[test]
    fn talking_over_the_far_voice_does_not_spoil_what_was_learned() {
        let (far, own) = (voice(5, 24), voice(6, 24));
        // 相手は 10 秒から 1 秒ずつ話して休み、自分は 6〜14 秒に重ねる。回り込みは小さい。
        let talks = |i: usize| i < 10 * RATE || (i / RATE) % 2 == 0;
        let there = |i: usize| if talks(i) { far[i] } else { 0.0 };
        let input: Vec<f32> = (0..24 * RATE)
            .flat_map(|i| {
                let mine = if (6 * RATE..14 * RATE).contains(&i) {
                    own[i]
                } else {
                    0.0
                };
                let echo = i.checked_sub(400).map_or(0.0, |i| 0.12 * there(i));
                [mine + echo, there(i)]
            })
            .collect();
        let out = run(&input);
        assert!(level(&out, 0, 15..23) < -80.0, "{}", level(&out, 0, 15..23));
        assert!((level(&out, 0, 7..13) - level(&input, 0, 7..13)).abs() < 1.0);
    }

    /// 自分の声だけが会議から戻るとき、その遅れを「相手の声の回り込み」と取り違えない。
    #[test]
    fn returning_own_voice_is_not_taken_for_the_far_voice() {
        // 似た音が 0.85 秒おきに続く声。戻りの 0.25 秒とは別の所にも山ができる。
        let (word, other) = (voice(7, 2), voice(8, 14));
        let own: Vec<f32> = (0..14 * RATE)
            .map(|i| 0.7 * word[i % 13_600] + 0.7 * other[i])
            .collect();
        let input: Vec<f32> = (0..14 * RATE)
            .flat_map(|i| [own[i], 0.3 * at_time(&own, i, 4_000)])
            .collect();
        let mut echo = EchoRemover::new();
        echo.process(&input, &mut Vec::new());
        assert_eq!(echo.lags()[0], None);
    }

    /// 遅れが分かるまで待たせた後も、声の始まりより前に別の所の音を出さない。
    #[test]
    fn nothing_is_heard_before_the_first_voice() {
        let far = voice(9, 6);
        for echo in [0.0, 0.3] {
            let input: Vec<f32> = (0..7 * RATE)
                .flat_map(|i| [echo * at_time(&far, i, RATE + 400), at_time(&far, i, RATE)])
                .collect();
            let out = run(&input);
            assert!(out[..2 * (RATE - N)].iter().all(|x| x.abs() < 1e-3));
        }
    }

    /// 短い音・空・壊れた値でも、長さを変えず、壊れた値を残さない。
    #[test]
    fn short_and_broken_input_keep_the_length() {
        assert_eq!(run(&[]), [0.0; 0]);
        for frames in [1, 100, HOP, 5_000] {
            assert_eq!(run(&vec![0.1; frames * 2]).len(), frames * 2);
        }
        let mut input: Vec<f32> = voice(4, 6).iter().flat_map(|x| [*x, *x]).collect();
        input[RATE] = f32::NAN;
        input[RATE + 3] = f32::INFINITY;
        assert!(run(&input).iter().all(|x| x.is_finite()));
    }
}
