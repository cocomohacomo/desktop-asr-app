//! ASR の配送をアクターへ渡すレーン（件数・容量の上限、溢れた分のジャーナルからの読み戻し、計測）。
//!
//! 認識のスレッドは [`send_asr`] でレーンへ積み、アクターは知らせ（[`Message::AsrWake`]）を
//! 受けて順に反映する。

use messages::tr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use asr_adapter::{Delivery, FeedStats};
use contract::CoreEvent;
use domain::JobId;

use super::{Actor, Message, engine};

/// 1 回の [`Message::AsrWake`] で反映する ASR 配送の上限（GPT-REV-002）。
const ASR_WAKE_MAX_ITEMS: usize = 256;

/// 1 回の [`Message::AsrWake`] で反映に使う時間の目安。
const ASR_WAKE_MAX_TIME: Duration = Duration::from_millis(20);

/// Actor mailbox の ASR 配送を end-to-end で計測するスナップショット。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AsrMailboxStats {
    pub accepted: u64,
    pub applied: u64,
    pub stale_rejected: u64,
    pub send_failures: u64,
    pub pending: u64,
    pub peak_pending: u64,
    pub queued_payload_bytes: u64,
    pub peak_queued_payload_bytes: u64,
    pub partial_accepted: u64,
    pub semantic_accepted: u64,
    pub control_accepted: u64,
    pub oldest_pending_age: Duration,
    /// レーンが溢れて本文を手放し、受領番号だけ残した semantic イベント（GPT-MEM-002A）。
    pub spilled: u64,
    /// 手放した本文をジャーナルから読み戻して反映した件数。
    pub replayed: u64,
    /// 後の Partial に置き換えた・溢れて捨てた Partial（Partial は最新だけが意味を持つ）。
    pub partial_coalesced: u64,
    /// 本文を持ったまま待っている件数とバイト数（上限 [`AsrLaneLimits`] の対象）。
    pub resident: u64,
    pub resident_payload_bytes: u64,
    /// 本文を手放して受領番号の範囲で待っている件数（GPT-REV-001）。
    pub spilled_waiting: u64,
    /// レーンの要素の数（本文を持つ配送 + 受領番号の範囲）。待っている件数ではなく、
    /// レーンが持つ管理情報の大きさ。溢れている間も Final の件数に比例して増えない。
    pub lane_entries: u64,
}

/// `EventPump` と Actor mailbox をまたぐ保守的な ASR 滞留スナップショット。
///
/// `pending_upper_bound` は両層の pending の和。単一配送スレッドから Actor への
/// handoff 中は同じ1件が両層に計上されるため、最大1件だけ過大になる。
/// payload bytes は各層の概算値の和であり、allocator 実使用量ではない。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AsrPipelineStats {
    pub actor: AsrMailboxStats,
    pub upstream: Option<FeedStats>,
    pub pending_upper_bound: u64,
    pub pending_payload_bytes_estimate: u64,
    pub oldest_pending_age: Duration,
}

pub(super) fn combine_asr_pipeline_stats(
    actor: AsrMailboxStats,
    upstream: Option<FeedStats>,
) -> AsrPipelineStats {
    let upstream_pending = upstream.map_or(0, |stats| stats.events_pending);
    let upstream_bytes = upstream.map_or(0, |stats| stats.events_pending_payload_bytes);
    let upstream_age = upstream.map_or(Duration::ZERO, |stats| stats.events_oldest_pending_age);
    AsrPipelineStats {
        actor,
        upstream,
        pending_upper_bound: actor.pending.saturating_add(upstream_pending),
        pending_payload_bytes_estimate: actor.queued_payload_bytes.saturating_add(upstream_bytes),
        oldest_pending_age: actor.oldest_pending_age.max(upstream_age),
    }
}

/// Actor 側の ASR の受け口の上限（GPT-MEM-002A）。本文を持ったまま待つ件数とバイト数。
/// バイト数は [`delivery_payload_bytes`] の概算（容量と構造体の大きさ。RSS そのものではない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AsrLaneLimits {
    pub max_resident: u64,
    pub max_resident_bytes: u64,
}

impl Default for AsrLaneLimits {
    fn default() -> Self {
        Self {
            max_resident: 1024,
            max_resident_bytes: 8 * 1024 * 1024,
        }
    }
}

/// Actor へ渡す ASR 配送の受け口（GPT-MEM-002A）。
///
/// 以前は配送ごとに Actor の無制限の mpsc へ本文ごと積んでいたので、Actor が遅いと
/// `EventPump` の上限を抜けた分が Actor 側に溜まり続けた。今は:
/// - 配送はこのレーン（順序つき）に積み、Actor の mpsc には知らせ（[`Message::AsrWake`]）を
///   高々 1 件だけ置く。知らせはレーンのロック下で送るので、配送より後に送られた
///   メッセージ（`JobFinished` など）が配送より先に処理されることはない。
/// - 本文を持ったまま待つのは [`AsrLaneLimits`] まで。超えた semantic イベントのうち
///   耐久ジャーナルに書き済み（受領番号がある）ものは本文を手放し、Actor が反映するときに
///   ジャーナルから読み戻す（Final を失わず、順序も変えない）。
/// - 手放したイベントは 1 件ずつ並べず、同じジャーナルの連続した受領番号を 1 つの範囲
///   （[`SpilledRun`]）にまとめる（GPT-REV-001）。ジャーナルは追記の順に番号を振るので、
///   溢れている間に届く Final は 1 つの範囲に収まる。範囲が分かれるのは、間に本文を持つ配送
///   （ジャーナルの無い経路・制御の知らせ）やエンジンの世代の変わり目が入ったときだけなので、
///   レーンの要素の数は本文を持つ配送の数 + 世代の数で抑えられる。
/// - Partial は直前の Partial（同じチャンネル）を置き換え、溢れているときは捨てる（明示的な間引き）。
/// - 投入側（`EventPump` の配送スレッド）は待たない。Actor が `EventPump` の排出を待つ間も
///   デッドロックしない。
/// - 上限を超えて本文を持つのは、ジャーナルの無い経路（再認識・制御の知らせ）だけ。
///   これらは Job の長さで有限。
#[derive(Default)]
struct AsrLane {
    limits: AsrLaneLimits,
    pub(super) items: std::collections::VecDeque<LaneItem>,
    /// Actor の mpsc に知らせがある、または Actor が取り出し中。
    wake_pending: bool,
    /// Actor が終わった（以後は受け付けない）。
    pub(super) closed: bool,
    resident: u64,
    resident_bytes: u64,
    /// 範囲で待っているイベントの数。
    spilled_waiting: u64,
}

enum LaneItem {
    /// 本文を持ったまま待つ配送。
    Resident(QueuedAsr),
    /// 本文を手放した、同じジャーナルの連続したイベント。
    Spilled(SpilledRun),
}

/// 本文を手放した semantic イベントの範囲（`first.sequence..=last`）。
struct SpilledRun {
    pub(super) generation: Option<u64>,
    /// 次に反映するイベントの受領番号。
    pub(super) first: engine::JournalReceipt,
    pub(super) last: u64,
    /// 範囲の先頭のイベントを受け付けた時刻（滞留時間の計測）。
    since: Instant,
}

impl SpilledRun {
    /// 続きの番号なら範囲を伸ばす。
    pub(super) fn extend(
        &mut self,
        generation: Option<u64>,
        receipt: &engine::JournalReceipt,
    ) -> bool {
        let follows = self.generation == generation
            && self.first.journal_id == receipt.journal_id
            && self.first.job == receipt.job
            && self.first.generation == receipt.generation
            && self.last.checked_add(1) == Some(receipt.sequence);
        if follows {
            self.last = receipt.sequence;
        }
        follows
    }
}

#[derive(Default)]
pub(super) struct AsrMailboxMetrics {
    lane: Mutex<AsrLane>,
    spilled: AtomicU64,
    pub(super) replayed: AtomicU64,
    partial_coalesced: AtomicU64,
    pub(super) next_id: AtomicU64,
    pub(super) accepted: AtomicU64,
    pub(super) applied: AtomicU64,
    stale_rejected: AtomicU64,
    send_failures: AtomicU64,
    pub(super) pending: AtomicU64,
    peak_pending: AtomicU64,
    queued_payload_bytes: AtomicU64,
    peak_queued_payload_bytes: AtomicU64,
    partial_accepted: AtomicU64,
    semantic_accepted: AtomicU64,
    control_accepted: AtomicU64,
    enqueued: Mutex<std::collections::HashMap<u64, (Instant, u64)>>,
}

impl AsrMailboxMetrics {
    #[cfg(test)]
    fn with_limits(limits: AsrLaneLimits) -> Self {
        let metrics = Self::default();
        metrics
            .lane
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .limits = limits;
        metrics
    }

    fn lane(&self) -> std::sync::MutexGuard<'_, AsrLane> {
        self.lane.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// レーンの先頭を取り出す（範囲なら先頭の 1 件）。空なら知らせの印を下ろして `None`
    /// （同じロック下なので、その後の配送は新しい知らせを送る）。
    pub(super) fn take_next(self: &Arc<Self>) -> Option<QueuedAsr> {
        let mut lane = self.lane();
        let Some(front) = lane.items.front_mut() else {
            lane.wake_pending = false;
            return None;
        };
        let queued = match front {
            LaneItem::Spilled(run) => {
                let queued =
                    QueuedAsr::from_spilled(run.generation, run.first.clone(), Arc::clone(self));
                if run.first.sequence == run.last {
                    lane.items.pop_front();
                } else {
                    run.first.sequence += 1;
                }
                lane.spilled_waiting -= 1;
                return Some(queued);
            }
            LaneItem::Resident(_) => {
                let Some(LaneItem::Resident(queued)) = lane.items.pop_front() else {
                    unreachable!("先頭は本文を持つ配送")
                };
                queued
            }
        };
        lane.resident -= 1;
        lane.resident_bytes -= queued.bytes;
        Some(queued)
    }

    /// 区切って反映した後: 残りがあれば `true`（知らせの印は立てたまま、呼び出し側が送り直す）。
    /// 空なら印を下ろす（同じロック下で確かめるので、この後の配送は新しい知らせを送る）。
    fn continue_wake(&self) -> bool {
        let mut lane = self.lane();
        if lane.items.is_empty() {
            lane.wake_pending = false;
            false
        } else {
            true
        }
    }

    /// Actor が終わった: 以後は受け付けず、残りは送れなかったものとして数える。
    pub(super) fn close_lane(self: &Arc<Self>) {
        let items: Vec<LaneItem> = {
            let mut lane = self.lane();
            lane.closed = true;
            lane.wake_pending = false;
            lane.resident = 0;
            lane.resident_bytes = 0;
            lane.spilled_waiting = 0;
            lane.items.drain(..).collect()
        };
        for item in items {
            match item {
                LaneItem::Resident(mut queued) => queued.mark_send_failed(),
                LaneItem::Spilled(run) => {
                    let mut receipt = run.first.clone();
                    for sequence in run.first.sequence..=run.last {
                        receipt.sequence = sequence;
                        QueuedAsr::from_spilled(run.generation, receipt.clone(), Arc::clone(self))
                            .mark_send_failed();
                    }
                }
            }
        }
    }

    pub(super) fn snapshot(&self) -> AsrMailboxStats {
        let (resident, resident_payload_bytes, spilled_waiting, lane_entries, spilled_since) = {
            let lane = self.lane();
            let spilled_since = lane
                .items
                .iter()
                .filter_map(|item| match item {
                    LaneItem::Spilled(run) => Some(run.since),
                    LaneItem::Resident(_) => None,
                })
                .min();
            (
                lane.resident,
                lane.resident_bytes,
                lane.spilled_waiting,
                lane.items.len() as u64,
                spilled_since,
            )
        };
        let enqueued = self.enqueued.lock().unwrap_or_else(PoisonError::into_inner);
        AsrMailboxStats {
            accepted: self.accepted.load(Ordering::Acquire),
            applied: self.applied.load(Ordering::Acquire),
            stale_rejected: self.stale_rejected.load(Ordering::Acquire),
            send_failures: self.send_failures.load(Ordering::Acquire),
            pending: self.pending.load(Ordering::Acquire),
            peak_pending: self.peak_pending.load(Ordering::Acquire),
            queued_payload_bytes: self.queued_payload_bytes.load(Ordering::Acquire),
            peak_queued_payload_bytes: self.peak_queued_payload_bytes.load(Ordering::Acquire),
            partial_accepted: self.partial_accepted.load(Ordering::Acquire),
            semantic_accepted: self.semantic_accepted.load(Ordering::Acquire),
            control_accepted: self.control_accepted.load(Ordering::Acquire),
            spilled: self.spilled.load(Ordering::Acquire),
            replayed: self.replayed.load(Ordering::Acquire),
            partial_coalesced: self.partial_coalesced.load(Ordering::Acquire),
            resident,
            resident_payload_bytes,
            spilled_waiting,
            lane_entries,
            oldest_pending_age: enqueued
                .values()
                .map(|(at, _)| at.elapsed())
                .chain(spilled_since.map(|since| since.elapsed()))
                .max()
                .unwrap_or_default(),
        }
    }
}

pub(super) struct QueuedAsr {
    pub(super) generation: Option<u64>,
    journal_receipt: Option<engine::JournalReceipt>,
    /// `None` なら本文を手放した（ジャーナルから読み戻す, [`AsrLane`]）か、反映のため取り出した。
    pub(super) delivery: Option<Box<Delivery>>,
    /// 本文の概算バイト数。
    pub(super) bytes: u64,
    pub(super) id: u64,
    pub(super) metrics: Arc<AsrMailboxMetrics>,
    pub(super) applied: bool,
    /// 範囲（[`SpilledRun`]）から取り出した semantic イベント。滞留の計上は `enqueued` の表に無く、
    /// `pending` だけを持つ。
    spilled: bool,
}

impl QueuedAsr {
    pub(super) fn new(
        generation: Option<u64>,
        delivery: Delivery,
        journal_receipt: Option<engine::JournalReceipt>,
        metrics: Arc<AsrMailboxMetrics>,
    ) -> Self {
        let bytes = delivery_payload_bytes(&delivery);
        let id = metrics.next_id.fetch_add(1, Ordering::AcqRel) + 1;
        let pending = metrics.pending.fetch_add(1, Ordering::AcqRel) + 1;
        metrics.peak_pending.fetch_max(pending, Ordering::AcqRel);
        let queued_bytes = metrics
            .queued_payload_bytes
            .fetch_add(bytes, Ordering::AcqRel)
            + bytes;
        metrics
            .peak_queued_payload_bytes
            .fetch_max(queued_bytes, Ordering::AcqRel);
        metrics.accepted.fetch_add(1, Ordering::AcqRel);
        match &delivery {
            Delivery::Partial(_) => {
                metrics.partial_accepted.fetch_add(1, Ordering::AcqRel);
            }
            Delivery::Event(_) => {
                metrics.semantic_accepted.fetch_add(1, Ordering::AcqRel);
            }
            _ => {
                metrics.control_accepted.fetch_add(1, Ordering::AcqRel);
            }
        }
        metrics
            .enqueued
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, (Instant::now(), bytes));
        Self {
            generation,
            journal_receipt,
            delivery: Some(Box::new(delivery)),
            bytes,
            id,
            metrics,
            applied: false,
            spilled: false,
        }
    }

    /// 受け付けた semantic イベントの本文を手放して範囲に入れるときの計上（[`SpilledRun`]）。
    /// 表（`enqueued`）には載せず、`pending` と受け付けの数だけを数える。
    fn account_spilled(metrics: &AsrMailboxMetrics) {
        let pending = metrics.pending.fetch_add(1, Ordering::AcqRel) + 1;
        metrics.peak_pending.fetch_max(pending, Ordering::AcqRel);
        metrics.accepted.fetch_add(1, Ordering::AcqRel);
        metrics.semantic_accepted.fetch_add(1, Ordering::AcqRel);
        metrics.spilled.fetch_add(1, Ordering::AcqRel);
    }

    /// 範囲から 1 件取り出す（本文はジャーナルから読み戻す）。
    fn from_spilled(
        generation: Option<u64>,
        receipt: engine::JournalReceipt,
        metrics: Arc<AsrMailboxMetrics>,
    ) -> Self {
        Self {
            generation,
            journal_receipt: Some(receipt),
            delivery: None,
            bytes: 0,
            id: 0,
            metrics,
            applied: false,
            spilled: true,
        }
    }

    fn is_partial(&self) -> bool {
        matches!(self.delivery.as_deref(), Some(Delivery::Partial(_)))
    }

    /// Partial の入力チャンネル。
    fn partial_channel(&self) -> Option<i32> {
        match self.delivery.as_deref() {
            Some(Delivery::Partial(event)) => Some(event.channel),
            _ => None,
        }
    }

    /// 後の Partial に置き換えられた・溢れて捨てた Partial。
    fn mark_coalesced(&mut self) {
        self.metrics
            .partial_coalesced
            .fetch_add(1, Ordering::AcqRel);
        self.applied = true;
    }

    fn mark_send_failed(&mut self) {
        self.metrics.accepted.fetch_sub(1, Ordering::AcqRel);
        self.metrics.send_failures.fetch_add(1, Ordering::AcqRel);
        match self.delivery.as_deref() {
            Some(Delivery::Partial(_)) => {
                self.metrics.partial_accepted.fetch_sub(1, Ordering::AcqRel);
            }
            Some(Delivery::Event(_)) => {
                self.metrics
                    .semantic_accepted
                    .fetch_sub(1, Ordering::AcqRel);
            }
            Some(_) => {
                self.metrics.control_accepted.fetch_sub(1, Ordering::AcqRel);
            }
            None if self.spilled => {
                self.metrics
                    .semantic_accepted
                    .fetch_sub(1, Ordering::AcqRel);
            }
            None => {}
        }
    }

    pub(super) fn mark_applied(&mut self, stale: bool) {
        if !self.applied {
            if stale {
                self.metrics.stale_rejected.fetch_add(1, Ordering::AcqRel);
            } else {
                self.metrics.applied.fetch_add(1, Ordering::AcqRel);
            }
            self.applied = true;
        }
    }
}

impl Drop for QueuedAsr {
    fn drop(&mut self) {
        if self.spilled {
            self.metrics.pending.fetch_sub(1, Ordering::AcqRel);
            return;
        }
        if let Some((_, bytes)) = self
            .metrics
            .enqueued
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.id)
        {
            self.metrics.pending.fetch_sub(1, Ordering::AcqRel);
            self.metrics
                .queued_payload_bytes
                .fetch_sub(bytes, Ordering::AcqRel);
        }
    }
}

/// 配送 1 件が持つメモリの概算（GPT-REV-004）。文字列・配列は長さではなく確保した容量で、
/// さらにレーンの要素と配送の構造体の大きさを足す（少なめに見積もらない）。allocator の
/// 管理領域や断片化は含まないので、プロセスの RSS の上限そのものではない。
fn delivery_payload_bytes(delivery: &Delivery) -> u64 {
    fn text(value: Option<&String>) -> usize {
        value.map_or(0, String::capacity)
    }
    fn event_bytes(event: &asr_adapter::AsrEvent) -> usize {
        event.text.capacity()
            + text(event.raw_text.as_ref())
            + text(event.speaker.as_ref())
            + text(event.other_speaker.as_ref())
            + text(event.speaker_name.as_ref())
            + text(event.speaker_status.as_ref())
            + text(event.correction_options.as_ref())
            + text(event.language.as_ref())
            + event.char_times.capacity() * std::mem::size_of::<f64>()
    }
    let heap = match delivery {
        Delivery::Event(event) | Delivery::Partial(event) => event_bytes(event),
        Delivery::InputLost { reason, .. } => reason.capacity(),
        Delivery::Ready(_) | Delivery::Failed(_) => 0,
    };
    (heap + std::mem::size_of::<Delivery>() + std::mem::size_of::<LaneItem>()) as u64
}

fn receipt_targets_current_job(
    receipt: &engine::JournalReceipt,
    current_job: Option<(JobId, u64)>,
) -> bool {
    current_job.is_some_and(|(job_id, generation)| {
        job_id == receipt.job && generation == receipt.generation
    })
}

/// 受領番号のイベントを今の耐久ジャーナルから読む（本文を手放した配送の読み戻し）。
fn read_spilled_event(
    active: Option<&mut engine::ActiveJournal>,
    receipt: &engine::JournalReceipt,
) -> Result<asr_adapter::AsrEvent, String> {
    let session = active
        .filter(|session| {
            session.job == receipt.job
                && session.generation == receipt.generation
                && session.journal_id == receipt.journal_id
        })
        .ok_or(tr!("appActorAsrLane.readSpilledEvent"))?;
    let record = session
        .journal
        .read_record_at(receipt.sequence)
        .map_err(|e| tr!("appActorAsrLane.readSpilledEvent2", e = e))?
        .filter(|record| record.generation == receipt.generation)
        .ok_or(tr!("appActorAsrLane.readSpilledEvent3"))?;
    record
        .event
        .ok_or_else(|| tr!("appActorAsrLane.readSpilledEvent4").to_owned())
}

/// ASR の配送を Actor のレーンへ積む（[`AsrLane`]）。待たない。
pub(super) fn send_asr(
    sender: &Sender<Message>,
    generation: Option<u64>,
    delivery: Delivery,
    journal_receipt: Option<engine::JournalReceipt>,
    metrics: &Arc<AsrMailboxMetrics>,
) {
    let full = |lane: &AsrLane, bytes: u64| {
        lane.resident >= lane.limits.max_resident.max(1)
            || lane.resident_bytes.saturating_add(bytes) > lane.limits.max_resident_bytes
    };
    let mut lane = metrics.lane();
    // 耐久ジャーナルに書き済みの semantic イベントは、溢れていれば本文を手放して範囲に入れる。
    if let (Delivery::Event(_), Some(receipt)) = (&delivery, journal_receipt.as_ref())
        && !lane.closed
        && full(&lane, delivery_payload_bytes(&delivery))
    {
        drop(delivery);
        QueuedAsr::account_spilled(metrics);
        lane.spilled_waiting += 1;
        let extended = match lane.items.back_mut() {
            Some(LaneItem::Spilled(run)) => run.extend(generation, receipt),
            _ => false,
        };
        if !extended {
            lane.items.push_back(LaneItem::Spilled(SpilledRun {
                generation,
                first: receipt.clone(),
                last: receipt.sequence,
                since: Instant::now(),
            }));
        }
        wake(sender, lane, metrics, None);
        return;
    }
    drop(lane);
    let mut queued = QueuedAsr::new(generation, delivery, journal_receipt, Arc::clone(metrics));
    let mut lane = metrics.lane();
    if lane.closed {
        drop(lane);
        queued.mark_send_failed();
        return;
    }
    let mut dropped = None;
    if queued.is_partial() {
        // 末尾に続く Partial のうち、同じチャンネルのものを置き換える。
        let channel = queued.partial_channel();
        let replaced = lane
            .items
            .iter()
            .enumerate()
            .rev()
            .map_while(|(at, item)| match item {
                LaneItem::Resident(last)
                    if last.is_partial() && last.generation == queued.generation =>
                {
                    Some((at, last.partial_channel()))
                }
                _ => None,
            })
            .find(|(_, other)| *other == channel)
            .map(|(at, _)| at);
        if let Some(at) = replaced {
            let Some(LaneItem::Resident(mut last)) = lane.items.remove(at) else {
                unreachable!("置き換える Partial")
            };
            lane.resident -= 1;
            lane.resident_bytes -= last.bytes;
            last.mark_coalesced();
            dropped = Some(last);
        } else if full(&lane, queued.bytes) {
            drop(lane);
            queued.mark_coalesced();
            return;
        }
    }
    lane.resident += 1;
    lane.resident_bytes += queued.bytes;
    lane.items.push_back(LaneItem::Resident(queued));
    wake(sender, lane, metrics, dropped);
}

/// レーンに積んだ後、知らせが無ければ Actor へ送る（ロック下で送る）。
fn wake(
    sender: &Sender<Message>,
    mut lane: std::sync::MutexGuard<'_, AsrLane>,
    metrics: &Arc<AsrMailboxMetrics>,
    dropped: Option<QueuedAsr>,
) {
    if !lane.wake_pending {
        lane.wake_pending = true;
        // ロック下で送る: この配送より後に送られるメッセージは、この知らせより後ろに並ぶ。
        if sender.send(Message::AsrWake).is_err() {
            drop(lane);
            drop(dropped);
            metrics.close_lane();
            return;
        }
    }
    drop(lane);
    drop(dropped);
}

impl Actor {
    /// レーンの配送を順に反映する（[`Message::AsrWake`]）。一度に [`ASR_WAKE_MAX_ITEMS`] 件・
    /// [`ASR_WAKE_MAX_TIME`] までにして、残りがあれば知らせを自分へ送り直す（GPT-REV-002）。
    /// 溢れて溜まった分を反映する間も、利用者の操作（編集・保存・取り消し）が待たされ続けない。
    /// 知らせの印は立てたままなので、投入側は新しい知らせを送らない（知らせは高々 1 件のまま）。
    pub(super) fn apply_asr_lane(&mut self) {
        let started = Instant::now();
        for _ in 0..ASR_WAKE_MAX_ITEMS {
            let Some(queued) = self.asr_metrics.take_next() else {
                return;
            };
            let events = self.apply_queued_asr(queued);
            self.broadcast(&events);
            if started.elapsed() >= ASR_WAKE_MAX_TIME {
                break;
            }
        }
        if self.asr_metrics.continue_wake() {
            // Actor 自身が受け口を持っているので送れないことはない。
            let _ = self.sender.send(Message::AsrWake);
        }
    }

    /// レーンの配送をすべて反映する（順序を守る必要のある知らせの前と、終了時）。
    pub(super) fn drain_asr_lane(&mut self) {
        while let Some(queued) = self.asr_metrics.take_next() {
            let events = self.apply_queued_asr(queued);
            self.broadcast(&events);
        }
    }

    /// 本文を手放した配送をジャーナルから読み戻す（[`AsrLane`]）。
    fn replay_spilled(&self, receipt: &engine::JournalReceipt) -> Result<Delivery, String> {
        let mut active = self
            .engine
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let event = read_spilled_event(active.as_mut(), receipt)?;
        self.asr_metrics.replayed.fetch_add(1, Ordering::AcqRel);
        Ok(Delivery::Event(event))
    }

    fn apply_queued_asr(&mut self, mut queued: QueuedAsr) -> Vec<CoreEvent> {
        let receipt = queued.journal_receipt.take();

        // A delayed callback can outlive its Job. Validate its identity once, before
        // branching on the payload, so every receipt-bearing path uses the same gate.
        if let Some(receipt) = receipt.as_ref() {
            // A cancellation marks the job as cancelling before the feeder's final
            // drain. Journal receipts already accepted by the adapter still belong to that
            // job and must be applied before JobFinished closes the durable boundary.
            let current_job = self
                .core
                .current_job_for_journal()
                .map(|job| (job.id, job.generation.0));
            if !receipt_targets_current_job(receipt, current_job) {
                queued.mark_applied(true);
                return Vec::new();
            }
        }

        let delivery = match (queued.delivery.take(), receipt.as_ref()) {
            (Some(delivery), _) => *delivery,
            (None, Some(receipt)) => match self.replay_spilled(receipt) {
                Ok(delivery) => delivery,
                Err(reason) => {
                    self.fail_event_journal(receipt.job);
                    return self
                        .core
                        .apply_delivery(Delivery::Failed(asr_adapter::AsrError::Load(reason)));
                }
            },
            (None, None) => unreachable!("本文を手放すのは受領番号のある配送だけ"),
        };

        match (receipt, delivery) {
            (Some(receipt), Delivery::Event(event)) => {
                let receipt_matches_active_session = self
                    .engine
                    .journal
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_ref()
                    .is_some_and(|session| {
                        session.job == receipt.job
                            && session.generation == receipt.generation
                            && session.journal_id == receipt.journal_id
                    });
                if !receipt_matches_active_session {
                    self.fail_event_journal(receipt.job);
                    return self.core.apply_delivery(Delivery::Failed(
                        asr_adapter::AsrError::Load(tr!("appActorAsrLane.readSpilledEvent").into()),
                    ));
                }
                match self.core.apply_journaled_event(
                    &receipt.journal_id,
                    receipt.generation,
                    receipt.sequence,
                    event,
                ) {
                    Ok((_, events)) => {
                        queued.mark_applied(false);
                        events
                    }
                    Err(error) => {
                        self.fail_event_journal(receipt.job);
                        self.core
                            .apply_delivery(Delivery::Failed(asr_adapter::AsrError::Load(tr!(
                                "appActorAsrLane.applyQueuedAsr",
                                error = error
                            ))))
                    }
                }
            }
            (Some(receipt), _) => {
                self.fail_event_journal(receipt.job);
                self.core
                    .apply_delivery(Delivery::Failed(asr_adapter::AsrError::Load(
                        tr!("appActorAsrLane.applyQueuedAsr2").into(),
                    )))
            }
            (None, delivery) => {
                let stale = queued
                    .generation
                    .is_some_and(|generation| generation != self.engine.generation());
                let events = if stale {
                    Vec::new()
                } else {
                    self.engine_delivery(queued.generation, delivery)
                };
                queued.mark_applied(stale);
                events
            }
        }
    }
}

#[cfg(test)]
mod journal_receipt_target_tests {
    use super::*;

    fn receipt(job: JobId, generation: u64) -> engine::JournalReceipt {
        engine::JournalReceipt {
            journal_id: "0123456789abcdef0123456789abcdef".into(),
            job,
            generation,
            sequence: 1,
        }
    }

    #[test]
    fn journal_receipt_is_rejected_after_its_job_finishes() {
        let old_job = JobId::parse("job0000000000001").unwrap();
        let current_job = JobId::parse("job0000000000002").unwrap();
        assert!(!receipt_targets_current_job(
            &receipt(old_job, 7),
            Some((current_job, 8)),
        ));
        assert!(!receipt_targets_current_job(&receipt(old_job, 7), None));
    }

    #[test]
    fn journal_receipt_requires_exact_job_and_generation() {
        let job = JobId::parse("job0000000000003").unwrap();
        assert!(receipt_targets_current_job(
            &receipt(job, 9),
            Some((job, 9)),
        ));
        assert!(!receipt_targets_current_job(
            &receipt(job, 9),
            Some((job, 10)),
        ));
    }
}

#[cfg(test)]
mod asr_pipeline_stats_tests {
    use super::*;

    #[test]
    fn cross_layer_snapshot_is_conservative_and_handles_missing_upstream() {
        let actor = AsrMailboxStats {
            pending: 7,
            queued_payload_bytes: 900,
            oldest_pending_age: Duration::from_millis(80),
            ..AsrMailboxStats::default()
        };
        let upstream = FeedStats {
            events_pending: 3,
            events_pending_payload_bytes: 400,
            events_oldest_pending_age: Duration::from_millis(120),
            ..FeedStats::default()
        };
        let combined = combine_asr_pipeline_stats(actor, Some(upstream));
        assert_eq!(combined.pending_upper_bound, 10);
        assert_eq!(combined.pending_payload_bytes_estimate, 1_300);
        assert_eq!(combined.oldest_pending_age, Duration::from_millis(120));
        assert_eq!(combined.actor, actor);
        assert_eq!(combined.upstream, Some(upstream));

        let without_upstream = combine_asr_pipeline_stats(actor, None);
        assert_eq!(without_upstream.pending_upper_bound, actor.pending);
        assert_eq!(
            without_upstream.pending_payload_bytes_estimate,
            actor.queued_payload_bytes
        );
        assert_eq!(
            without_upstream.oldest_pending_age,
            actor.oldest_pending_age
        );
    }

    #[test]
    fn cross_layer_pending_upper_bound_saturates_on_overflow() {
        let actor = AsrMailboxStats {
            pending: u64::MAX,
            ..AsrMailboxStats::default()
        };
        let upstream = FeedStats {
            events_pending: 1,
            ..FeedStats::default()
        };
        assert_eq!(
            combine_asr_pipeline_stats(actor, Some(upstream)).pending_upper_bound,
            u64::MAX
        );
    }
}

#[cfg(test)]
mod asr_mailbox_metrics_tests {
    use super::*;

    #[test]
    fn mailbox_metrics_track_accept_apply_and_release() {
        let metrics = Arc::new(AsrMailboxMetrics::default());
        let mut queued = QueuedAsr::new(
            None,
            Delivery::InputLost {
                samples: 16_000,
                reason: "input overrun".into(),
            },
            None,
            Arc::clone(&metrics),
        );
        let pending = metrics.snapshot();
        assert_eq!(pending.accepted, 1);
        assert_eq!(pending.pending, 1);
        assert_eq!(pending.peak_pending, 1);
        // 概算は文字列の容量と、配送・レーンの要素の大きさ（GPT-REV-004）。
        assert!(pending.queued_payload_bytes >= "input overrun".len() as u64);
        assert!(
            pending.queued_payload_bytes
                >= (std::mem::size_of::<Delivery>() + std::mem::size_of::<LaneItem>()) as u64
        );
        assert_eq!(pending.control_accepted, 1);
        assert!(pending.oldest_pending_age <= Duration::from_secs(1));

        queued.mark_applied(false);
        drop(queued);
        let drained = metrics.snapshot();
        assert_eq!(drained.applied, 1);
        assert_eq!(drained.pending, 0);
        assert_eq!(drained.queued_payload_bytes, 0);
        assert_eq!(drained.oldest_pending_age, Duration::ZERO);
    }

    #[test]
    fn stale_generation_is_counted_separately_from_applied_events() {
        let metrics = Arc::new(AsrMailboxMetrics::default());
        let mut queued = QueuedAsr::new(
            Some(7),
            Delivery::InputLost {
                samples: 1,
                reason: "stale".into(),
            },
            None,
            Arc::clone(&metrics),
        );
        queued.mark_applied(true);
        drop(queued);
        let stats = metrics.snapshot();
        assert_eq!(stats.accepted, 1);
        assert_eq!(stats.applied, 0);
        assert_eq!(stats.stale_rejected, 1);
        assert_eq!(stats.pending, 0);
    }
}

#[cfg(test)]
mod asr_lane_tests {
    use super::*;
    use asr_adapter::{AsrEvent, EventKind};
    use std::sync::mpsc;
    use std::thread;

    fn limits(max_resident: u64) -> AsrLaneLimits {
        AsrLaneLimits {
            max_resident,
            max_resident_bytes: u64::MAX,
        }
    }

    fn final_event(text: &str) -> Delivery {
        Delivery::Event(AsrEvent::new(EventKind::Final, text))
    }

    fn partial(text: &str) -> Delivery {
        Delivery::Partial(AsrEvent::new(EventKind::Partial, text))
    }

    fn texts(metrics: &Arc<AsrMailboxMetrics>) -> Vec<Option<String>> {
        let mut out = Vec::new();
        while let Some(mut queued) = metrics.take_next() {
            out.push(match queued.delivery.as_deref() {
                Some(Delivery::Event(e) | Delivery::Partial(e)) => Some(e.text.clone()),
                Some(_) => Some("control".into()),
                None => None,
            });
            queued.mark_applied(false);
        }
        out
    }

    /// 知らせは高々1件で、取り出し終えると次の配送が新しい知らせを送る。
    #[test]
    fn one_wake_per_burst_and_a_new_wake_after_draining() {
        let (sender, receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::default());
        for n in 0..5 {
            send_asr(&sender, None, final_event(&format!("f{n}")), None, &metrics);
        }
        assert_eq!(receiver.try_iter().count(), 1);
        assert_eq!(texts(&metrics).len(), 5);
        send_asr(&sender, None, final_event("next"), None, &metrics);
        assert_eq!(receiver.try_iter().count(), 1);
        assert_eq!(texts(&metrics), vec![Some("next".into())]);
        assert_eq!(metrics.snapshot().pending, 0);
    }

    /// Partial は直前の Partial を置き換える。Final をまたいでは置き換えない。
    #[test]
    fn partials_are_coalesced_but_never_across_a_final() {
        let (sender, _receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::default());
        for d in [
            partial("p1"),
            partial("p2"),
            final_event("f"),
            partial("p3"),
            partial("p4"),
        ] {
            send_asr(&sender, Some(1), d, None, &metrics);
        }
        let stats = metrics.snapshot();
        assert_eq!(stats.partial_coalesced, 2);
        assert_eq!(stats.resident, 3);
        assert_eq!(
            texts(&metrics),
            vec![Some("p2".into()), Some("f".into()), Some("p4".into())]
        );
        assert_eq!(metrics.snapshot().pending, 0);
    }

    /// 同時に話しているチャンネルの Partial は、互いに置き換えない。
    #[test]
    fn partials_are_coalesced_per_channel() {
        let (sender, _receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::default());
        let on = |channel, text: &str| {
            Delivery::Partial(AsrEvent {
                channel,
                ..AsrEvent::new(EventKind::Partial, text)
            })
        };
        for d in [on(0, "a1"), on(1, "b1"), on(0, "a2"), on(1, "b2")] {
            send_asr(&sender, Some(1), d, None, &metrics);
        }
        assert_eq!(metrics.snapshot().resident, 2);
        assert_eq!(texts(&metrics), vec![Some("a2".into()), Some("b2".into())]);
    }

    /// 上限を超えても、ジャーナルの無い Final と制御の知らせは捨てない（有限な経路）。
    /// 溢れているときの Partial は捨てる。
    #[test]
    fn unjournaled_finals_stay_resident_and_partials_are_dropped_when_full() {
        let (sender, _receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::with_limits(limits(2)));
        for n in 0..4 {
            send_asr(&sender, None, final_event(&format!("f{n}")), None, &metrics);
        }
        send_asr(&sender, None, partial("p"), None, &metrics);
        let stats = metrics.snapshot();
        assert_eq!(stats.resident, 4);
        assert_eq!(stats.spilled, 0);
        assert_eq!(stats.partial_coalesced, 1);
        assert_eq!(texts(&metrics).len(), 4);
    }

    /// 送れなくなった（Actor が終わった）ら、以後は受け付けず送れなかったと数える。
    #[test]
    fn closed_lane_counts_send_failures() {
        let (sender, receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::default());
        send_asr(&sender, None, final_event("queued"), None, &metrics);
        drop(receiver);
        metrics.close_lane();
        send_asr(&sender, None, final_event("late"), None, &metrics);
        let stats = metrics.snapshot();
        assert_eq!(stats.send_failures, 2);
        assert_eq!(stats.pending, 0);
        assert_eq!(stats.resident, 0);
        assert!(metrics.take_next().is_none());
    }

    /// GPT-MEM-002A の本体: 上限を超えた耐久済み Final は本文を手放し、本文を持つ件数・
    /// バイトは上限に収まる。読み戻すと全件が順に、重複なく、元の本文で戻る。
    #[test]
    fn journaled_finals_spill_beyond_the_limit_and_replay_in_order() {
        let root = std::env::temp_dir().join(format!(
            "app-core-asr-lane-{}-{:?}",
            std::process::id(),
            thread::current().id()
        ));
        let job = JobId::parse("job0000000000077").unwrap();
        let signal = engine::JournalFailureSignal::default();
        signal.accept_events.store(true, Ordering::Release);
        let mut session =
            engine::ActiveJournal::open(&root, "project000000077", job, 3, 1, signal).unwrap();
        let (sender, receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::with_limits(limits(3)));
        for n in 1..=10 {
            let (delivery, receipt) = session
                .record_delivery(final_event(&format!("final-{n}")))
                .unwrap();
            send_asr(&sender, Some(1), delivery, receipt, &metrics);
            send_asr(&sender, Some(1), partial("p"), None, &metrics);
            let stats = metrics.snapshot();
            assert!(
                stats.resident <= 3 + 1,
                "本文を持つのは上限まで（+置き換え中の Partial）"
            );
        }
        assert_eq!(receiver.try_iter().count(), 1);
        let stats = metrics.snapshot();
        // 本文を持つのは F1・P・F2 の3件。残りの Final 8 件は本文を手放し、溢れた Partial は捨てる。
        assert_eq!(stats.spilled, 8);
        assert_eq!(stats.resident, 3);
        let mut got = Vec::new();
        while let Some(mut queued) = metrics.take_next() {
            let event = match queued.delivery.take().map(|d| *d) {
                Some(Delivery::Event(event)) => event,
                Some(Delivery::Partial(_)) => {
                    queued.mark_applied(false);
                    continue;
                }
                Some(_) => unreachable!(),
                None => read_spilled_event(
                    Some(&mut session),
                    queued.journal_receipt.as_ref().expect("受領番号"),
                )
                .unwrap(),
            };
            got.push(event.text);
            queued.mark_applied(false);
        }
        let expected: Vec<String> = (1..=10).map(|n| format!("final-{n}")).collect();
        assert_eq!(got, expected);
        let stats = metrics.snapshot();
        assert_eq!(stats.pending, 0);
        assert_eq!(stats.queued_payload_bytes, 0);
        // 別のジャーナルの受領番号では読み戻さない。
        let mut wrong = engine::JournalReceipt {
            journal_id: session.journal_id.clone(),
            job,
            generation: 3,
            sequence: 99,
        };
        assert!(read_spilled_event(Some(&mut session), &wrong).is_err());
        wrong.sequence = 1;
        wrong.generation = 4;
        assert!(read_spilled_event(Some(&mut session), &wrong).is_err());
        assert!(read_spilled_event(None, &wrong).is_err());
        drop(session);
        let _ = std::fs::remove_dir_all(root);
    }

    /// GPT-REV-001: 溢れている間に届く Final が何件でも、レーンの要素（管理情報）は増えない。
    /// 連続した受領番号は 1 つの範囲にまとまり、間に本文を持つ配送が入ると範囲が分かれる。
    /// 送れなくなったときは、範囲の件数ぶんを送れなかったと数える。
    #[test]
    fn spilled_finals_share_one_range_entry_however_many_arrive() {
        const EVENTS: u64 = 10_000;
        let root = std::env::temp_dir().join(format!(
            "app-core-asr-range-{}-{:?}",
            std::process::id(),
            thread::current().id()
        ));
        let job = JobId::parse("job0000000000078").unwrap();
        let signal = engine::JournalFailureSignal::default();
        signal.accept_events.store(true, Ordering::Release);
        let mut session =
            engine::ActiveJournal::open(&root, "project000000078", job, 3, 1, signal).unwrap();
        let (sender, receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::with_limits(limits(3)));
        let mut record = |n: u64| {
            session
                .record_delivery(final_event(&format!("final-{n}")))
                .unwrap()
        };
        for n in 1..=EVENTS {
            let (delivery, receipt) = record(n);
            send_asr(&sender, Some(1), delivery, receipt, &metrics);
            let stats = metrics.snapshot();
            assert!(stats.lane_entries <= 4, "{n}: {}", stats.lane_entries);
        }
        // 制御の知らせ（本文を持つ）が入ると、その後の Final は新しい範囲になる。
        send_asr(
            &sender,
            Some(1),
            Delivery::InputLost {
                samples: 1,
                reason: "gap".into(),
            },
            None,
            &metrics,
        );
        let (delivery, receipt) = record(EVENTS + 1);
        send_asr(&sender, Some(1), delivery, receipt, &metrics);
        assert_eq!(receiver.try_iter().count(), 1);
        let stats = metrics.snapshot();
        assert_eq!(stats.resident, 4);
        assert_eq!(stats.spilled_waiting, EVENTS + 1 - 3);
        assert_eq!(stats.lane_entries, 3 + 1 + 1 + 1);
        assert_eq!(stats.pending, EVENTS + 2);
        assert_eq!(
            stats.queued_payload_bytes,
            metrics.snapshot().resident_payload_bytes
        );

        // 先頭の 5 件を順に反映する（範囲の先頭から 1 件ずつ取り出す）。
        let mut got = Vec::new();
        for _ in 0..5 {
            let mut queued = metrics.take_next().unwrap();
            let event = match queued.delivery.take().map(|d| *d) {
                Some(Delivery::Event(event)) => event,
                Some(_) => unreachable!(),
                None => read_spilled_event(
                    Some(&mut session),
                    queued.journal_receipt.as_ref().expect("受領番号"),
                )
                .unwrap(),
            };
            got.push(event.text);
            queued.mark_applied(false);
        }
        let expected: Vec<String> = (1..=5).map(|n| format!("final-{n}")).collect();
        assert_eq!(got, expected);
        assert_eq!(metrics.snapshot().pending, EVENTS + 2 - 5);

        // 残りは送れなかったと数え、滞留は 0 に戻る。
        metrics.close_lane();
        let stats = metrics.snapshot();
        assert_eq!(stats.pending, 0);
        assert_eq!(stats.send_failures, EVENTS + 2 - 5);
        assert_eq!(stats.applied, 5);
        assert_eq!(stats.accepted, 5);
        assert_eq!(stats.semantic_accepted, 5);
        assert_eq!((stats.lane_entries, stats.spilled_waiting), (0, 0));
        drop(session);
        let _ = std::fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod asr_wake_budget_tests {
    use super::*;
    use crate::core::Core;
    use asr_adapter::{AsrEvent, EventKind};
    use std::sync::mpsc;

    fn stale_final(sender: &Sender<Message>, metrics: &Arc<AsrMailboxMetrics>, n: usize) {
        send_asr(
            sender,
            Some(999),
            Delivery::Event(AsrEvent::new(EventKind::Final, format!("f{n}"))),
            None,
            metrics,
        );
    }

    /// GPT-REV-002: 1 回の知らせで反映するのは上限まで。残りは知らせを送り直して後で続け、
    /// その間に届いた利用者の操作が先に処理される。順序の関係する知らせの前には全部反映する。
    #[test]
    fn a_wake_applies_a_bounded_batch_and_ordered_messages_drain_the_rest() {
        let (sender, receiver) = mpsc::channel();
        let core = Core::new(
            domain::testing::standard(),
            Vec::new(),
            Box::new(domain::testing::SequentialIdSource::default()),
        );
        let mut actor = Actor::new_for_test(core, sender.clone());
        let metrics = Arc::clone(&actor.asr_metrics);
        let total = ASR_WAKE_MAX_ITEMS * 2 + 10;
        for n in 0..total {
            stale_final(&sender, &metrics, n);
        }
        assert!(matches!(receiver.try_recv(), Ok(Message::AsrWake)));
        assert!(receiver.try_recv().is_err(), "知らせは 1 件");

        actor.handle(Message::AsrWake);
        let stats = metrics.snapshot();
        assert!(stats.stale_rejected <= ASR_WAKE_MAX_ITEMS as u64);
        assert!(stats.stale_rejected > 0);
        assert!(stats.pending > 0);
        // 続きの知らせが 1 件だけ並び、投入側は新しい知らせを送らない。
        stale_final(&sender, &metrics, total);
        assert!(matches!(receiver.try_recv(), Ok(Message::AsrWake)));
        assert!(receiver.try_recv().is_err());

        // 配送の後に送られる知らせ（ここでは入力の扱いの報告）の前に残りを全部反映する。
        actor.handle(Message::InputModeUsed(None));
        let stats = metrics.snapshot();
        assert_eq!(stats.stale_rejected, total as u64 + 1);
        assert_eq!((stats.pending, stats.lane_entries), (0, 0));

        // 空になった後の知らせは何もせず印を下ろし、次の配送は新しい知らせを送る。
        actor.handle(Message::AsrWake);
        stale_final(&sender, &metrics, total + 1);
        assert!(matches!(receiver.try_recv(), Ok(Message::AsrWake)));
    }
}

#[cfg(test)]
mod asr_mailbox_send_failure_tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn failed_mailbox_send_is_not_reported_as_accepted_or_pending() {
        let (sender, receiver) = mpsc::channel::<Message>();
        drop(receiver);
        let metrics = Arc::new(AsrMailboxMetrics::default());
        send_asr(
            &sender,
            None,
            Delivery::InputLost {
                samples: 1,
                reason: "send failure".into(),
            },
            None,
            &metrics,
        );
        let stats = metrics.snapshot();
        assert_eq!(stats.accepted, 0);
        assert_eq!(stats.send_failures, 1);
        assert_eq!(stats.pending, 0);
        assert_eq!(stats.queued_payload_bytes, 0);
        assert_eq!(stats.control_accepted, 0);
    }
}

#[cfg(test)]
mod asr_pipeline_slow_consumer_tests {
    use super::*;
    use asr_adapter::{AsrEvent, EventKind};
    use events::EventPump;
    use std::sync::mpsc;

    fn feed_stats_from_pump(stats: events::EventPumpStats) -> FeedStats {
        FeedStats {
            events_pending: stats.pending,
            events_pending_peak: stats.peak_pending,
            events_oldest_pending_age: stats.oldest_pending_age,
            events_accepted: stats.accepted,
            events_completed: stats.completed,
            events_handler_panics: stats.handler_panics,
            events_pending_payload_bytes: stats.pending_payload_bytes,
            events_peak_pending_payload_bytes: stats.peak_pending_payload_bytes,
            ..FeedStats::default()
        }
    }

    #[test]
    fn slow_actor_consumer_exposes_backlog_in_both_layers_without_losing_finals() {
        let metrics = Arc::new(AsrMailboxMetrics::default());
        let (actor_sender, actor_receiver) = mpsc::channel::<Message>();
        let (handler_started_tx, handler_started_rx) = mpsc::channel();
        let (release_handler_tx, release_handler_rx) = mpsc::channel();

        let handler_metrics = Arc::clone(&metrics);
        let mut first_delivery = true;
        let pump = EventPump::new(
            move |delivery| {
                send_asr(&actor_sender, None, delivery, None, &handler_metrics);
                // Hold only the first handoff. The Actor mailbox now owns one event
                // while later Finals remain queued upstream.
                if first_delivery {
                    first_delivery = false;
                    let _ = handler_started_tx.send(());
                    let _ = release_handler_rx.recv();
                }
            },
            |_| {},
        )
        .unwrap();

        for seq in 1..=4 {
            let mut event = AsrEvent::new(EventKind::Final, format!("final-{seq}"));
            event.seq = seq;
            assert!(pump.post(Delivery::Event(event)));
        }

        handler_started_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("first event should reach the Actor mailbox");

        let actor_while_blocked = metrics.snapshot();
        let upstream_while_blocked = feed_stats_from_pump(pump.stats());
        let combined_while_blocked =
            combine_asr_pipeline_stats(actor_while_blocked, Some(upstream_while_blocked));

        assert_eq!(actor_while_blocked.pending, 1);
        assert_eq!(upstream_while_blocked.events_pending, 4);
        assert_eq!(combined_while_blocked.pending_upper_bound, 5);
        assert!(
            combined_while_blocked.pending_upper_bound
                >= actor_while_blocked.pending + upstream_while_blocked.events_pending
        );

        release_handler_tx.send(()).unwrap();
        pump.drain();

        let actor_after_upstream_drain = metrics.snapshot();
        let upstream_after_drain = feed_stats_from_pump(pump.stats());
        let combined_after_drain =
            combine_asr_pipeline_stats(actor_after_upstream_drain, Some(upstream_after_drain));
        assert_eq!(upstream_after_drain.events_pending, 0);
        assert_eq!(actor_after_upstream_drain.pending, 4);
        assert_eq!(combined_after_drain.pending_upper_bound, 4);

        let mut received_sequences = Vec::new();
        let wakes: Vec<Message> = actor_receiver.try_iter().collect();
        assert_eq!(wakes.len(), 1, "知らせは高々1件");
        assert!(matches!(wakes[0], Message::AsrWake));
        while let Some(mut queued) = metrics.take_next() {
            let Some(Delivery::Event(event)) = queued.delivery.as_deref() else {
                panic!("every queued item must remain a Final event");
            };
            assert_eq!(event.kind, EventKind::Final);
            received_sequences.push(event.seq);
            queued.mark_applied(false);
            drop(queued);
        }

        assert_eq!(received_sequences, vec![1, 2, 3, 4]);
        let fully_drained = combine_asr_pipeline_stats(
            metrics.snapshot(),
            Some(feed_stats_from_pump(pump.stats())),
        );
        assert_eq!(fully_drained.pending_upper_bound, 0);
        assert_eq!(fully_drained.actor.accepted, 4);
        assert_eq!(fully_drained.actor.applied, 4);
        assert_eq!(fully_drained.actor.pending, 0);
        assert_eq!(fully_drained.upstream.unwrap().events_completed, 4);
    }
}
