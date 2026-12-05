//! Jobごとの現行世代の管理。

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use domain::{Generation, JobId};

/// Jobごとの現行世代を管理し、キャンセル後・再開後に届いた古い世代のイベントを判定する。
///
/// ネイティブ側の処理を即時停止できなくても、世代を進めることで遅延イベントを無効化できる。
/// スレッドセーフ。
#[derive(Debug, Default)]
pub struct JobGenerationTracker {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Jobごとの最新世代。キャンセル後も記録を残し、古い世代が復活しないようにする。
    latest: HashMap<JobId, Generation>,
    /// 現在実行中（キャンセルされていない）のJob。
    active: HashSet<JobId>,
}

impl JobGenerationTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Jobを開始（または再開）し、新しい世代を返す。以前の世代は無効になる。
    pub fn start(&self, job: JobId) -> Generation {
        let mut state = self.lock();
        let next = state
            .latest
            .get(&job)
            .copied()
            .unwrap_or(Generation::INITIAL)
            .next();
        state.latest.insert(job, next);
        state.active.insert(job);
        next
    }

    /// Jobをキャンセル・終了する。以後、そのJobのどの世代のイベントも現行とみなさない。
    pub fn invalidate(&self, job: JobId) {
        self.lock().active.remove(&job);
    }

    /// イベントの世代が現行か。キャンセル済みJob・未知のJob・古い世代は `false`。
    pub fn is_current(&self, job: JobId, generation: Generation) -> bool {
        let state = self.lock();
        state.active.contains(&job) && state.latest.get(&job) == Some(&generation)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        // 状態は各操作で整合したまま更新されるため、毒化しても使い続けてよい。
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
