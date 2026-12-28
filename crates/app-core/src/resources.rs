//! 機能の状態と、メモリ不足による機能の制限（UX-14, 基本仕様 16.37.4）。
//!
//! - 機能の状態（`FeatureStates`）はエンジンの作り手（[`crate::EngineFactory::features`]）が知っている
//!   範囲を、接続時に受け取って保持し、購読開始時にも送る。
//! - 空きメモリが少なければ、任意の重い機能（英語モデル・話者識別）を次のエンジンの作り直しから止める
//!   （リアルタイムの録音・認識を優先する, 16.15）。録音・認識中の条件は変えない。
//! - しきい値は仮の値で、実機の計測で決め直す（16.18.11）。

use contract::{CoreEvent, FeatureEntry, FeatureKey};

use crate::core::Core;

/// これより空きが少なければ英語モデルを止める（MB, 仮）。
/// 8 GB 機では編集しながら空きが 2 GB を切ることがあり、約 70 MB の英語モデルまで
/// 止めていた。話者識別と同じ 1 GB 未満だけ止める。
pub const LOW_MEMORY_ENGLISH_MB: u64 = 1024;
/// これより空きが少なければ話者識別も止める（MB, 仮。ライブラリの低メモリ構成と同じく話者分離を外す）。
pub const LOW_MEMORY_DIARIZATION_MB: u64 = 1024;

/// 空きメモリ（MB）から、止める機能を決める。分からなければ何も止めない。
pub fn limited_by_memory(available_mb: Option<u64>) -> Vec<FeatureKey> {
    let Some(mb) = available_mb else {
        return Vec::new();
    };
    let mut limited = Vec::new();
    if mb < LOW_MEMORY_ENGLISH_MB {
        limited.push(FeatureKey::EnglishModel);
    }
    if mb < LOW_MEMORY_DIARIZATION_MB {
        limited.push(FeatureKey::Diarization);
    }
    limited
}

impl Core {
    pub(crate) fn features_event(&self) -> CoreEvent {
        CoreEvent::FeatureStates {
            features: self.settings.features.clone(),
        }
    }

    /// 機能の状態を置き換える（エンジンの作り手から）。
    pub fn set_features(&mut self, features: Vec<FeatureEntry>) -> Vec<CoreEvent> {
        if features == self.settings.features {
            return Vec::new();
        }
        self.settings.features = features;
        vec![self.features_event()]
    }

    /// メモリで止めている機能。
    pub fn memory_limits(&self) -> &[FeatureKey] {
        &self.settings.limited_by_memory
    }

    /// 空きメモリを測り直した。止める機能が変われば状態を知らせる（エンジンは次の作り直しで従う）。
    pub fn set_available_memory(&mut self, available_mb: Option<u64>) -> Vec<CoreEvent> {
        let limited = limited_by_memory(available_mb);
        if limited == self.settings.limited_by_memory {
            return Vec::new();
        }
        self.settings.limited_by_memory = limited;
        self.settings.changed = true;
        vec![self.status_event()]
    }

    /// 認識の後に、ライブラリが選んだ入力の扱いを受け取る（変われば認識設定を送り直す）。
    pub fn set_input_mode_used(&mut self, used: Option<String>) -> Vec<CoreEvent> {
        let used = used.filter(|m| !m.is_empty());
        self.remember_input_mode(used.as_deref());
        if used.is_none() || used == self.settings.input_mode_used {
            return Vec::new();
        }
        self.settings.input_mode_used = used;
        vec![self.asr_settings_event()]
    }

    /// 今の音声に決まった入力の扱いを覚える。短い範囲の再認識と、判定の前に止めたかもしれない
    /// 認識の値は使わない（統計には前の音声の値が残る）。
    fn remember_input_mode(&mut self, used: Option<&str>) {
        let recognition = &mut self.recognition;
        if recognition.rerecognition.is_none()
            && !recognition.text.is_running()
            && recognition.job.is_some_and(|job| !job.cancelling)
            && recognition.audio.as_ref().is_some_and(|a| a.channels > 1)
        {
            recognition.audio_input_mode = used.map(str::to_owned);
        }
    }

    /// 始める認識に使う入力の扱い。自動判定は短い範囲では話し声が足りず mix になるので、
    /// 同じ音声の全体で決まった扱いを使う。自動でない・まだ決まっていなければ無い。
    pub(crate) fn rerecognition_input_mode(&self) -> Option<String> {
        if self.effective_recognition_mode() != contract::RecognitionMode::Auto {
            return None;
        }
        let partial =
            self.recognition.rerecognition.is_some() || self.recognition.text.is_running();
        partial
            .then(|| self.recognition.audio_input_mode.clone())
            .flatten()
    }

    /// 録音を Web会議の音声として認識するか。マイクと PC の音を分けて認識し（自動の判定を待たない）、
    /// マイクの話者とそれ以外を分ける。混ぜる認識モードを選んでいればそれに従う。
    pub(crate) fn recognizes_recording_as_meeting(&self) -> bool {
        self.input_is_meeting() && self.recognizes_channels()
    }

    /// 今の音声を Web会議の音声として認識するか。開き直した文書では、マイクの話者がいれば録った音声とみなす。
    pub(crate) fn recognizes_audio_as_meeting(&self) -> bool {
        let stereo = self
            .recognition
            .audio
            .as_ref()
            .is_some_and(|a| a.channels == 2);
        stereo
            && self.recognizes_channels()
            && (self.recognition.audio_meeting || self.microphone_speaker().is_some())
    }

    fn recognizes_channels(&self) -> bool {
        self.effective_recognition_mode() != contract::RecognitionMode::Mix
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 空きメモリから止める機能を決める() {
        assert_eq!(limited_by_memory(None), Vec::new());
        assert_eq!(limited_by_memory(Some(8000)), Vec::new());
        assert_eq!(limited_by_memory(Some(1500)), Vec::new());
        assert_eq!(
            limited_by_memory(Some(500)),
            vec![FeatureKey::EnglishModel, FeatureKey::Diarization]
        );
    }

    #[test]
    fn ライブラリが選んだ入力の扱いを認識設定で知らせる() {
        let mut core = Core::new(
            domain::TranscriptDocument::empty(domain::SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(domain::testing::SequentialIdSource::default()),
        );
        assert_eq!(core.set_input_mode_used(None), Vec::new());
        let events = core.set_input_mode_used(Some("separate".into()));
        assert!(matches!(
            &events[..],
            [CoreEvent::AsrSettingsChanged { settings }]
                if settings.input_mode_used.as_deref() == Some("separate")
        ));
        // 同じ値・報告なしは送り直さない（前の値を保つ）。
        assert_eq!(
            core.set_input_mode_used(Some("separate".into())),
            Vec::new()
        );
        assert_eq!(core.set_input_mode_used(Some(String::new())), Vec::new());
    }
}
