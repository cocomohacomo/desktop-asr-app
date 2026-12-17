//! Job世代管理と順序付きイベント配送（7, 16.19.2, ロードマップP1-01）。

pub mod generation;
pub mod pump;

pub use generation::JobGenerationTracker;
pub use pump::{EventPoster, EventPump, EventPumpLimits, EventPumpStats};
