//! コアのファサード（docs/implementation-code-plan.md §6.1）。
//!
//! - [`Core`]は文書・Undo履歴・版を持ち、契約の [`contract::Command`] を処理して
//!   [`contract::CoreEvent`] を返す。ドメイン状態を変更するのはここだけ。
//! - [`CoreHandle`]は `Core` を専用スレッド（コアアクター、単一書込者）で動かし、
//!   任意のスレッドからコマンドを送り、イベントを購読する。
//! - [`projection`]はドメインの文書から画面向けの表示用射影と差分を作る。
//! - 認識（[`Recognizer`]、製品は `asr_adapter::LiveEngine`）の結果は、アクター経由で
//!   [`Core`] が文書へ反映する（Final は Chunk と Segment として末尾に加える）。
//! - 録音（[`Microphone`] が開く `audio::Source`）はアクターが `audio::Recorder` で
//!   ジャーナルへ永続化しながら認識器へ供給し、境界と失敗を [`Core`] が状態として持つ。
//! - 再生（`audio::Player`）は、何をどこから鳴らすかを [`Core`] が決め、アクターが実行する。

mod actor;
mod core;
pub mod demo;
mod playback;
pub mod projection;
mod recognition;
mod recording;

pub use actor::{AudioLoader, CoreHandle, EventSink, FileLoader, Microphone, Services, StreamSink};
pub use core::{Core, SpeakerEntry};
pub use playback::{PlaybackAction, PlaybackState, RATE_RANGE};
pub use recognition::{
    ActiveJob, AudioTrack, EngineAvailability, RecognitionInput, Recognizer, StartedJob,
};
pub use recording::{RecordingSession, RecordingStart};
