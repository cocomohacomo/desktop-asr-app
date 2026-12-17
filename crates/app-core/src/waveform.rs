//! 波形の表示用データ（16.23.2・16.27, P6）。
//!
//! - 文書の音声が替わったら（取り込み・開く・録音の終了）、アクターが別スレッドで
//!   `audio::PeakIndex` を作る。古い音声の作成は取り消し、届いた結果も世代（`epoch`）で捨てる。
//! - 保存で読み出し元が .vdoc 内へ移っても中身は同じなので作り直さない。
//! - UI は表示範囲と区間数を `RequestWaveform` で問い合わせ、Stream の `WaveformPeaks` で受け取る。
//!   波形のために音声・文書を変えない。

use std::sync::Arc;

use audio::{AudioSource, PeakIndex};
use contract::{
    CommandResult, CoreEvent, Progress, RejectCode, SamplePos, StreamEvent, WaveformLane,
    WaveformState, WaveformView,
};

use crate::core::Core;
use crate::recognition::AudioTrack;

/// 1 回の問い合わせの区間数の上限。
pub const MAX_WAVEFORM_BUCKETS: u32 = 8192;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Status {
    None,
    Preparing { done: u64 },
    Ready,
    Failed(String),
}

/// 波形の状態。
#[derive(Debug, Clone)]
pub struct Waveform {
    /// 音声が替わるたびに増える。
    epoch: u64,
    /// 音声の中身の識別情報（.vdoc 内なら SHA-256）。無ければアクターがファイルの情報から作る。
    identity: Option<String>,
    status: Status,
    index: Option<Arc<PeakIndex>>,
    /// 作成を頼んだ世代。
    requested: Option<u64>,
    /// 画面が一度でも波形を問い合わせた。それまでは作らない（波形を出さない画面のために
    /// 開く・取り込み・録音の終了のたびに音声全体を読み直さない）。以後は音声が替わるたびに作る。
    demanded: bool,
    /// 状態が変わり、まだ知らせていない。
    changed: bool,
}

impl Default for Waveform {
    fn default() -> Self {
        Self {
            epoch: 0,
            identity: None,
            status: Status::None,
            index: None,
            requested: None,
            demanded: false,
            changed: false,
        }
    }
}

/// アクターへの作成の依頼。
#[derive(Debug, Clone)]
pub struct WaveformJob {
    pub epoch: u64,
    pub source: AudioSource,
    pub identity: Option<String>,
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: u64,
}

impl Core {
    /// 文書の音声を替える（波形は作り直す）。`identity` は中身の識別情報（分かれば）。
    pub(crate) fn set_audio(&mut self, track: Option<AudioTrack>, identity: Option<String>) {
        // 音声が替わったら、前の録音の書けていない末尾は今の文書のものではない。
        self.audio_tail = None;
        let w = &mut self.waveform;
        w.epoch += 1;
        w.identity = identity;
        w.index = None;
        w.requested = None;
        w.status = if track.is_some() {
            Status::Preparing { done: 0 }
        } else {
            Status::None
        };
        w.changed = true;
        self.recognition.audio = track;
    }

    pub fn waveform_epoch(&self) -> u64 {
        self.waveform.epoch
    }

    pub(crate) fn waveform_event(&self) -> CoreEvent {
        let w = &self.waveform;
        let audio = self.recognition.audio.as_ref();
        let frames = audio.map_or(0, |a| a.frames);
        let (state, progress, reason) = match &w.status {
            Status::None => (WaveformState::None, Progress::None, None),
            Status::Preparing { done } => (
                WaveformState::Preparing,
                if frames > 0 {
                    Progress::Determinate {
                        done: (*done).min(frames),
                        total: frames,
                    }
                } else {
                    Progress::Indeterminate
                },
                None,
            ),
            Status::Ready => (WaveformState::Ready, Progress::None, None),
            Status::Failed(reason) => (WaveformState::Failed, Progress::None, Some(reason.clone())),
        };
        CoreEvent::WaveformChanged {
            waveform: WaveformView {
                state,
                progress,
                sample_rate: audio.map_or(0, |a| a.sample_rate),
                channels: audio.map_or(0, |a| a.channels),
                frames: SamplePos(frames),
                block_frames: w.index.as_ref().map_or(0, |i| i.block_frames()),
                reason,
            },
        }
    }

    /// 知らせていない変化があれば、その状態のイベント。
    pub fn take_waveform_change(&mut self) -> Option<CoreEvent> {
        std::mem::take(&mut self.waveform.changed).then(|| self.waveform_event())
    }

    /// 作るべき波形があれば依頼を返す（同じ世代は 1 回だけ。画面が問い合わせるまでは作らない）。
    pub fn waveform_job(&mut self) -> Option<WaveformJob> {
        let w = &mut self.waveform;
        if !w.demanded
            || !matches!(w.status, Status::Preparing { .. })
            || w.requested == Some(w.epoch)
        {
            return None;
        }
        let audio = self.recognition.audio.as_ref()?;
        w.requested = Some(w.epoch);
        Some(WaveformJob {
            epoch: w.epoch,
            source: audio.source.clone(),
            identity: w.identity.clone(),
            sample_rate: audio.sample_rate,
            channels: audio.channels,
            frames: audio.frames,
        })
    }

    /// 作成の途中経過（今の世代のものだけ）。
    pub fn waveform_progress(&mut self, epoch: u64, done: u64) {
        let w = &mut self.waveform;
        if epoch == w.epoch && matches!(w.status, Status::Preparing { .. }) {
            w.status = Status::Preparing { done };
            w.changed = true;
        }
    }

    /// 作成が終わった（古い世代の結果は捨てる）。
    pub fn waveform_finished(&mut self, epoch: u64, result: Result<PeakIndex, String>) {
        let w = &mut self.waveform;
        if epoch != w.epoch {
            return;
        }
        match result {
            Ok(index) => {
                w.index = Some(Arc::new(index));
                w.status = Status::Ready;
            }
            Err(reason) => w.status = Status::Failed(reason),
        }
        w.changed = true;
    }

    /// `RequestWaveform`: 表示範囲のピーク。まだ無ければ作成を始め、`FeatureUnavailable` で断る
    /// （`WaveformChanged` が `ready` になってから送り直す）。
    pub fn request_waveform(
        &mut self,
        request_id: u32,
        from: SamplePos,
        to: SamplePos,
        buckets: u32,
        per_channel: bool,
    ) -> Result<StreamEvent, CommandResult> {
        self.waveform.demanded = true;
        let Some(index) = &self.waveform.index else {
            let message = match &self.waveform.status {
                Status::None => "音声がありません。".to_owned(),
                Status::Preparing { .. } => "波形を準備しています。".to_owned(),
                Status::Failed(reason) => format!("波形を作れませんでした: {reason}"),
                Status::Ready => "波形がありません。".to_owned(),
            };
            return Err(CommandResult::rejected(
                RejectCode::FeatureUnavailable,
                message,
            ));
        };
        if to.0 <= from.0 {
            return Err(CommandResult::rejected(
                RejectCode::NoValidTime,
                "波形の範囲がありません。",
            ));
        }
        let buckets = buckets.clamp(1, MAX_WAVEFORM_BUCKETS) as usize;
        let lanes = index
            .query(from.0, to.0, buckets, per_channel)
            .into_iter()
            .map(|peaks| WaveformLane {
                min: peaks.iter().map(|p| p.min).collect(),
                max: peaks.iter().map(|p| p.max).collect(),
            })
            .collect();
        Ok(StreamEvent::WaveformPeaks {
            request_id,
            from,
            to,
            lanes,
        })
    }
}
