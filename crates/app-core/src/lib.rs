//! コアのファサード（docs/implementation-code-plan.md §6.1）。
//!
//! - [`Core`]は文書・Undo履歴・版を持ち、契約の [`contract::Command`] を処理して
//!   [`contract::CoreEvent`] を返す。ドメイン状態を変更するのはここだけ。
//! - [`CoreHandle`]は `Core` を専用スレッド（コアアクター、単一書込者）で動かし、
//!   任意のスレッドからコマンドを送り、イベントを購読する。
//! - [`projection`]はドメインの文書から画面向けの表示用射影と差分を作る。

mod actor;
mod core;
pub mod demo;
pub mod projection;

pub use actor::{CoreHandle, EventSink};
pub use core::{Core, SpeakerEntry};
