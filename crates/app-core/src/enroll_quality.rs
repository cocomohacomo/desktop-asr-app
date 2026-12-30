//! 声紋登録に使う音声の品質の検査（UX-02）。短すぎる・雑音が多い・音が割れているときは
//! 登録せず、その理由を知らせる（悪い声紋は話者識別を誤らせる）。

use messages::tr;

/// 声とみなす区間の合計の下限（秒）。`ENROLL_SECONDS` の下限と同じ。
pub const MIN_VOICED_SECONDS: f64 = 3.0;
/// 声と雑音の差（dB）の下限。
pub const MIN_SNR_DB: f64 = 10.0;
/// 上限に張り付いたサンプルの割合の上限。
pub const MAX_CLIPPED_RATIO: f64 = 0.005;

/// 20 ms ごとに見る。
const FRAME_SECONDS: f64 = 0.02;
/// これより小さい音は声とみなさない（dBFS）。
const SILENCE_DBFS: f64 = -50.0;
/// 雑音の大きさより何 dB 大きければ声とみなすか。
const VOICE_OVER_NOISE_DB: f64 = 6.0;
const CLIP_LEVEL: f32 = 0.999;

/// 測った品質。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnrollQuality {
    /// 声とみなした区間の合計（秒）。
    pub voiced_seconds: f64,
    /// 声の大きさ（中央値）と雑音の大きさ（下位 10%）の差（dB）。
    pub snr_db: f64,
    /// 上限に張り付いたサンプルの割合。
    pub clipped_ratio: f64,
}

impl EnrollQuality {
    /// 登録しない理由（無ければ空）。
    #[must_use]
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.voiced_seconds < MIN_VOICED_SECONDS {
            problems.push(tr!(
                "appEnrollQuality.problems",
                voiced_seconds = format_args!("{:.1}", self.voiced_seconds),
                min_voiced_seconds = format_args!("{:.0}", MIN_VOICED_SECONDS)
            ));
        }
        if self.snr_db < MIN_SNR_DB {
            problems.push(tr!(
                "appEnrollQuality.problems2",
                max = format_args!("{:.0}", self.snr_db.max(0.0)),
                min_snr_db = format_args!("{:.0}", MIN_SNR_DB)
            ));
        }
        if self.clipped_ratio > MAX_CLIPPED_RATIO {
            problems.push(tr!(
                "appEnrollQuality.problems3",
                clipped_ratio = format_args!("{:.1}", self.clipped_ratio * 100.0)
            ));
        }
        problems
    }
}

fn dbfs(rms: f64) -> f64 {
    if rms <= 0.0 {
        -120.0
    } else {
        20.0 * rms.log10()
    }
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )] // 0..len の添字
    let i = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[i]
}

/// mono の PCM の品質を測る。
#[must_use]
#[allow(clippy::cast_precision_loss)] // サンプル数は 2^52 を超えない
pub fn assess(samples: &[f32], sample_rate: u32) -> EnrollQuality {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 20 ms のサンプル数
    let frame = ((f64::from(sample_rate.max(1)) * FRAME_SECONDS) as usize).max(1);
    let mut levels: Vec<f64> = samples
        .chunks(frame)
        .filter(|c| c.len() == frame)
        .map(|c| {
            let power = c.iter().map(|&s| f64::from(s) * f64::from(s)).sum::<f64>();
            dbfs((power / c.len() as f64).sqrt())
        })
        .collect();
    let clipped = samples.iter().filter(|s| s.abs() >= CLIP_LEVEL).count();
    let clipped_ratio = if samples.is_empty() {
        0.0
    } else {
        clipped as f64 / samples.len() as f64
    };
    if levels.is_empty() {
        return EnrollQuality {
            voiced_seconds: 0.0,
            snr_db: 0.0,
            clipped_ratio,
        };
    }
    levels.sort_by(f64::total_cmp);
    let noise = percentile(&levels, 0.1);
    let threshold = (noise + VOICE_OVER_NOISE_DB).max(SILENCE_DBFS);
    let voiced: Vec<f64> = levels.iter().copied().filter(|&l| l > threshold).collect();
    let voiced_seconds = voiced.len() as f64 * frame as f64 / f64::from(sample_rate.max(1));
    // 声が無ければ差も無い。全部が声なら（雑音の区間が無い）下位 10% との差で見る。
    let snr_db = if voiced.is_empty() {
        0.0
    } else {
        percentile(&voiced, 0.5) - noise
    };
    EnrollQuality {
        voiced_seconds,
        snr_db,
        clipped_ratio,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 16_000;

    /// 0.5 秒ごとに声（440 Hz）と無音を交互に並べ、全体に雑音を足す。
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    fn speech(seconds: f64, voice: f32, noise: f32) -> Vec<f32> {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let n = (seconds * f64::from(RATE)) as usize;
        let mut seed = 12_345_u32;
        (0..n)
            .map(|i| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let white = (f64::from(seed >> 8) / f64::from(1_u32 << 24)) as f32 * 2.0 - 1.0;
                let t = i as f32 / RATE as f32;
                let on = (i / (RATE as usize / 2)) % 2 == 0;
                let tone = if on {
                    voice * (t * 440.0 * std::f32::consts::TAU).sin()
                } else {
                    0.0
                };
                tone + noise * white
            })
            .collect()
    }

    #[test]
    fn clean_speech_passes() {
        let q = assess(&speech(8.0, 0.3, 0.001), RATE);
        assert!(q.voiced_seconds >= 3.5, "{q:?}");
        assert!(q.snr_db > 30.0, "{q:?}");
        assert_eq!(q.problems(), Vec::<String>::new());
    }

    #[test]
    fn short_voice_is_reported() {
        let q = assess(&speech(4.0, 0.3, 0.001), RATE);
        assert!(q.voiced_seconds < 3.0, "{q:?}");
        let problems = q.problems();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("声の部分"), "{problems:?}");
    }

    #[test]
    fn noise_is_reported() {
        let q = assess(&speech(10.0, 0.05, 0.1), RATE);
        assert!(q.problems().iter().any(|p| p.contains("雑音")), "{q:?}");
    }

    #[test]
    fn clipping_is_reported() {
        let q = assess(
            &speech(10.0, 2.0, 0.001)
                .iter()
                .map(|s| s.clamp(-1.0, 1.0))
                .collect::<Vec<_>>(),
            RATE,
        );
        assert!(
            q.problems().iter().any(|p| p.contains("音が割れて")),
            "{q:?}"
        );
    }

    #[test]
    fn silence_has_no_voice() {
        let q = assess(&vec![0.0; RATE as usize * 5], RATE);
        assert!(q.voiced_seconds < f64::EPSILON);
        assert_eq!(q.problems().len(), 2, "{q:?}");
    }
}
