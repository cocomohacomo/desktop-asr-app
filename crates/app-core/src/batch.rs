//! バッチ文字起こしの実行（ADR-0006 §1・§7）。
//!
//! Job 1 件を専用のスレッドで処理する: 入力の確認 → Job 専用のエンジンで認識し、画面とは別の
//! [`Core`] で文書を組み立てる → 一時成果物に保存して検証・公開（`batch::publish`）。
//! 音声の供給は [`Governor`] に従い、録音・画面の認識の間は実時間の速さまでに抑え、
//! 画面のエンジンが遅れたら止める（16.15）。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use asr_adapter::Delivery;
use batch::{IdentityCheck, Job, JobDb, Stage};
use contract::{BatchThrottle, CommandResult};
use domain::{SampleRate, TranscriptDocument};

use crate::core::Core;
use crate::recognition::{AudioTrack, EngineAvailability, RecognitionInput, Recognizer};
use crate::settings::EngineConfig;

/// 画面のエンジンの遅れ（秒）がこれを超えたらバッチを待たせる。
pub const WAIT_BACKLOG_SEC: f64 = 2.0;
/// 待たせた後、遅れがこれを下回ったら縮退に戻す。
pub const RESUME_BACKLOG_SEC: f64 = 1.0;
/// 進捗を記録・報告する間隔。
const REPORT_EVERY: Duration = Duration::from_secs(1);
/// 止める合図・制限を確かめる間隔。
const POLL: Duration = Duration::from_millis(100);
/// エンジンの準備を待つ上限。
const READY_TIMEOUT: Duration = Duration::from_secs(600);

/// リアルタイム処理を優先するための制御（アクターが状態を入れ、バッチのスレッドが読む）。
#[derive(Default)]
pub(crate) struct Governor {
    /// 録音中・画面の認識中。
    realtime: AtomicBool,
    /// 画面のエンジン（遅れを読む）。
    live: Mutex<Option<Arc<dyn Recognizer>>>,
    /// 遅れのため待たせている（戻すときは低いしきい値で: 行き来を防ぐ）。
    waiting: AtomicBool,
}

impl std::fmt::Debug for Governor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Governor")
            .field("realtime", &self.realtime.load(Ordering::Acquire))
            .field("waiting", &self.waiting.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl Governor {
    pub(crate) fn set_realtime(&self, active: bool, live: Option<Arc<dyn Recognizer>>) {
        self.realtime.store(active, Ordering::Release);
        if let Ok(mut slot) = self.live.lock() {
            *slot = live;
        }
        if !active {
            self.waiting.store(false, Ordering::Release);
        }
    }

    /// 今の制限。
    pub(crate) fn throttle(&self) -> BatchThrottle {
        if !self.realtime.load(Ordering::Acquire) {
            return BatchThrottle::Full;
        }
        let backlog = self
            .live
            .lock()
            .ok()
            .and_then(|live| live.as_ref().and_then(|r| r.backlog_sec()));
        let waiting = self.waiting.load(Ordering::Acquire);
        let wait = match backlog {
            Some(sec) if waiting => sec > RESUME_BACKLOG_SEC,
            Some(sec) => sec > WAIT_BACKLOG_SEC,
            None => waiting,
        };
        self.waiting.store(wait, Ordering::Release);
        if wait {
            BatchThrottle::Waiting
        } else {
            BatchThrottle::Reduced
        }
    }
}

/// バッチのスレッドからアクターへの知らせ。
#[derive(Debug, Clone)]
pub(crate) struct BatchProgress {
    pub id: String,
    pub stage: Stage,
    pub done: u64,
    pub total: u64,
}

/// Job の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum JobOutcome {
    /// 公開して完了を記録した（公開先）。
    Completed(String),
    Failed(String),
    NeedsInput(String),
    /// 止める合図で止めた（状態はアクターが理由に応じて書く）。
    Stopped,
}

/// Job の実行に要るもの。
/// Job をまたいで使い回すバッチのエンジン。作るのに 1 ファイルあたり約 2 秒（モデルの読み込み）
/// かかるので、次の Job があり設定が同じなら作り直さない。次の Job が無い・設定が変わった・
/// 止めた・失敗したときは捨てる（モデルのメモリを持ち続けない）。
#[derive(Default)]
pub(crate) struct EngineCache(Mutex<Option<CachedEngine>>);

struct CachedEngine {
    config: EngineConfig,
    recognizer: Arc<dyn Recognizer>,
    route: Route,
}

/// エンジンの配送先（Job ごとの受け口に付け替える。`None` の間は捨てる）。
type Route = Arc<Mutex<Option<mpsc::Sender<Fed>>>>;

impl std::fmt::Debug for EngineCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineCache")
            .field("cached", &self.lock().is_some())
            .finish()
    }
}

impl EngineCache {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<CachedEngine>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// 設定が同じエンジンがあれば受け口を付け替えて返す（準備済み）。無ければ作る。
    fn acquire(
        &self,
        ctx: &JobContext,
        tx: &mpsc::Sender<Fed>,
    ) -> Result<(Arc<dyn Recognizer>, Route, bool), String> {
        let cached = self.lock().take();
        match cached {
            Some(cached) if cached.config == ctx.config => {
                *lock_route(&cached.route) = Some(tx.clone());
                return Ok((cached.recognizer, cached.route, true));
            }
            // 設定が変わった: 先に捨てて（2 つのモデルを同時に持たない）から作る。
            Some(stale) => discard(stale.recognizer),
            None => {}
        }
        let route: Route = Arc::new(Mutex::new(Some(tx.clone())));
        let sink_route = Arc::clone(&route);
        let recognizer = ctx.factory.create_batch(
            &ctx.config,
            Box::new(move |delivery| {
                if let Some(tx) = lock_route(&sink_route).as_ref() {
                    let _ = tx.send(Fed::Asr(Box::new(delivery)));
                }
            }),
        )?;
        Ok((recognizer, route, false))
    }

    /// Job が終わった。次の Job に使えるなら残し、そうでなければ捨てる。
    fn release(
        &self,
        config: &EngineConfig,
        recognizer: Arc<dyn Recognizer>,
        route: Route,
        keep: bool,
    ) {
        *lock_route(&route) = None;
        // 新しい時間軸にして、前の Job の遅れて届く報告（正文化など）を以後の配送から外す。
        if keep && recognizer.new_session().is_ok() {
            let replaced = self.lock().replace(CachedEngine {
                config: config.clone(),
                recognizer,
                route,
            });
            if let Some(old) = replaced {
                discard(old.recognizer);
            }
        } else {
            discard(recognizer);
        }
    }

    /// 使っていないエンジンを裏で捨てる（バッチが止まった・空になった）。モデルの解放を待つので
    /// Actor では待たない。
    pub(crate) fn clear_in_background(&self) {
        let Some(cached) = self.lock().take() else {
            return;
        };
        let recognizer = cached.recognizer;
        let keep = Arc::clone(&recognizer);
        if std::thread::Builder::new()
            .name("batch-engine-drop".into())
            .spawn(move || discard(recognizer))
            .is_err()
        {
            discard(keep);
        }
    }
}

fn lock_route(route: &Route) -> std::sync::MutexGuard<'_, Option<mpsc::Sender<Fed>>> {
    route
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 止めてから捨てる（モデルの解放を待つ）。
fn discard(recognizer: Arc<dyn Recognizer>) {
    let _ = recognizer.cancel();
    drop(recognizer);
}

pub(crate) struct JobContext {
    pub job: Job,
    pub db_path: PathBuf,
    pub factory: Arc<dyn crate::actor::EngineFactory>,
    /// Job をまたいで使い回すエンジン。
    pub engines: Arc<EngineCache>,
    pub config: EngineConfig,
    pub hotwords: Vec<String>,
    pub governor: Arc<Governor>,
    pub stop: Arc<AtomicBool>,
    pub report: Box<dyn Fn(BatchProgress) + Send>,
}

/// 供給のスレッドから Job のスレッドへ。
enum Fed {
    Asr(Box<Delivery>),
    Progress(u64),
    Finished(Result<(), String>),
}

/// Job を処理する（呼んだスレッドで最後まで）。
pub(crate) fn run_job(ctx: &JobContext) -> JobOutcome {
    match run(ctx) {
        Ok(outcome) => outcome,
        Err(message) => JobOutcome::Failed(message),
    }
}

fn run(ctx: &JobContext) -> Result<JobOutcome, String> {
    let db = JobDb::open(&ctx.db_path).map_err(|e| e.0)?;
    let job = &ctx.job;
    let report = |stage: Stage, done: u64, total: u64| {
        (ctx.report)(BatchProgress {
            id: job.id.clone(),
            stage,
            done,
            total,
        });
    };
    report(Stage::Checking, 0, 0);

    // 入力の確認（16.33）。
    match job.input.check() {
        IdentityCheck::Same => {}
        IdentityCheck::Missing(reason) => {
            return Ok(JobOutcome::NeedsInput(format!(
                "入力ファイルが見つからないか読めません: {reason}"
            )));
        }
        IdentityCheck::Changed(reason) => return Ok(JobOutcome::NeedsInput(reason)),
    }
    let input = Path::new(&job.input.path);
    let (sha, _) =
        batch::file_sha256(input).map_err(|e| format!("入力ファイルを読めません: {e}"))?;
    match &job.content_sha256 {
        Some(recorded) if *recorded != sha => {
            return Ok(JobOutcome::NeedsInput(
                "入力ファイルの内容が登録したときと違います。".into(),
            ));
        }
        Some(_) => {}
        None => db.set_content_sha256(&job.id, &sha).map_err(|e| e.0)?,
    }
    if ctx.stop.load(Ordering::Acquire) {
        return Ok(JobOutcome::Stopped);
    }
    let track = AudioTrack::open(&job.input.path)?;
    let total = track.frames;

    // バッチのエンジン（前の Job のものを使い回せれば使う）。
    let (tx, rx) = mpsc::channel::<Fed>();
    let (recognizer, route, ready) = ctx.engines.acquire(ctx, &tx)?;
    let outcome = recognize(ctx, &db, &recognizer, ready, track, (&tx, &rx), total);
    // 残すのは、正常に終わり、止める合図が無く、次の Job があるときだけ。
    // 捨てるとモデルの解放を待つが、このスレッドは Job 専用なので待ってよい。
    let keep = matches!(outcome, Ok(JobOutcome::Completed(_)))
        && !ctx.stop.load(Ordering::Acquire)
        && db.jobs().is_ok_and(|jobs| {
            jobs.iter()
                .any(|other| other.id != job.id && other.state.runnable())
        });
    ctx.engines.release(&ctx.config, recognizer, route, keep);
    outcome
}

/// エンジンの準備を待つ（止める合図も見る）。
fn wait_ready(ctx: &JobContext, rx: &mpsc::Receiver<Fed>) -> Result<Option<()>, String> {
    let deadline = Instant::now() + READY_TIMEOUT;
    loop {
        if ctx.stop.load(Ordering::Acquire) {
            return Ok(None);
        }
        match rx.recv_timeout(POLL) {
            Ok(Fed::Asr(delivery)) if matches!(*delivery, Delivery::Ready(_)) => {
                return Ok(Some(()));
            }
            Ok(Fed::Asr(delivery)) if matches!(*delivery, Delivery::Failed(_)) => {
                let Delivery::Failed(e) = *delivery else {
                    unreachable!()
                };
                return Err(format!("認識エンジンを準備できません: {e}"));
            }
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err("認識エンジンが止まりました。".into());
            }
        }
        if Instant::now() > deadline {
            return Err("認識エンジンの準備が終わりません。".into());
        }
    }
}

fn recognize(
    ctx: &JobContext,
    db: &JobDb,
    recognizer: &Arc<dyn Recognizer>,
    ready: bool,
    track: AudioTrack,
    (tx, rx): (&mpsc::Sender<Fed>, &mpsc::Receiver<Fed>),
    total: u64,
) -> Result<JobOutcome, String> {
    let job = &ctx.job;
    if !ready && wait_ready(ctx, rx)?.is_none() {
        return Ok(JobOutcome::Stopped);
    }
    if !ctx.hotwords.is_empty()
        && let Err(e) = recognizer.set_hotwords(&ctx.hotwords)
    {
        eprintln!("app-core: バッチのエンジンにホットワードを渡せません: {e}");
    }

    // 画面とは別の文書。
    let rate = SampleRate::new(track.sample_rate).ok_or("音声のサンプルレートが不正です。")?;
    let mut core = Core::new(
        TranscriptDocument::empty(rate),
        Vec::new(),
        Box::new(domain::RandomIdSource),
    );
    core.set_engine(EngineAvailability::Ready);
    let (result, _) = core.import_audio(track);
    if let CommandResult::Rejected { message, .. } = result {
        return Err(message);
    }
    let (active, input, _) = core.start_recognition().map_err(|r| match r {
        CommandResult::Rejected { message, .. } => message,
        CommandResult::Accepted => "認識を始められません。".into(),
    })?;

    // 供給のスレッド。
    let feeder = {
        let recognizer = Arc::clone(recognizer);
        let governor = Arc::clone(&ctx.governor);
        let stop = Arc::clone(&ctx.stop);
        let tx = tx.clone();
        std::thread::Builder::new()
            .name("batch-feed".into())
            .spawn(move || {
                let progress = tx.clone();
                let result = feed_governed(
                    recognizer.as_ref(),
                    &input,
                    &stop,
                    &governor,
                    &move |done| {
                        let _ = progress.send(Fed::Progress(done));
                    },
                );
                let result = result.and_then(|()| {
                    if stop.load(Ordering::Acquire) {
                        Ok(())
                    } else {
                        recognizer.finish()
                    }
                });
                let _ = tx.send(Fed::Finished(result));
            })
            .map_err(|e| format!("認識を始められません: {e}"))?
    };

    let mut last_report: Option<Instant> = None;
    let mut done = 0;
    let finished = loop {
        match rx.recv_timeout(POLL) {
            Ok(Fed::Asr(delivery)) => {
                core.apply_delivery(*delivery);
            }
            Ok(Fed::Progress(n)) => done = n,
            Ok(Fed::Finished(result)) => break result,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break Err("認識が止まりました。".into()),
        }
        if ctx.stop.load(Ordering::Acquire) {
            let _ = recognizer.cancel();
        }
        if last_report.is_none_or(|t| t.elapsed() >= REPORT_EVERY) {
            last_report = Some(Instant::now());
            let _ = db.progress(&job.id, Stage::Recognizing, done, total);
            (ctx.report)(BatchProgress {
                id: job.id.clone(),
                stage: Stage::Recognizing,
                done,
                total,
            });
        }
    };
    let _ = feeder.join();
    if ctx.stop.load(Ordering::Acquire) {
        return Ok(JobOutcome::Stopped);
    }
    // 確定の後に届いた報告を反映する。
    while let Ok(message) = rx.try_recv() {
        if let Fed::Asr(delivery) = message {
            core.apply_delivery(*delivery);
        }
    }
    core.finish_job(active.id, finished.clone().err());
    finished.map_err(|e| format!("認識に失敗しました: {e}"))?;

    save_and_publish(ctx, db, &mut core, total)
}

fn save_and_publish(
    ctx: &JobContext,
    db: &JobDb,
    core: &mut Core,
    total: u64,
) -> Result<JobOutcome, String> {
    let job = &ctx.job;
    (ctx.report)(BatchProgress {
        id: job.id.clone(),
        stage: Stage::Saving,
        done: total,
        total,
    });
    let output_dir = Path::new(&job.output_dir);
    if !output_dir.is_dir() {
        return Err(format!(
            "出力先のフォルダがありません: {}",
            output_dir.display()
        ));
    }
    let staging = batch::stage_path(output_dir, &job.input.path, &job.id);
    db.set_staging(&job.id, &staging.to_string_lossy())
        .map_err(|e| e.0)?;
    let (request, _) = core
        .begin_save(Some(&staging.to_string_lossy()))
        .map_err(|r| match r {
            CommandResult::Rejected { message, .. } => message,
            CommandResult::Accepted => "保存を始められません。".into(),
        })?;
    if let Err(e) = vdoc::save(&request.target, &request.snapshot) {
        let _ = std::fs::remove_file(&staging);
        return Err(format!("成果物を保存できません: {}", e.message));
    }
    let published = batch::publish(db, &job.id, &staging, None).map_err(|e| e.0)?;
    Ok(JobOutcome::Completed(
        published.path.to_string_lossy().into_owned(),
    ))
}

/// 1 秒ずつ供給する。制限に従って速さを抑え・待つ。供給したフレーム（元の音声）を知らせる。
fn feed_governed(
    recognizer: &dyn Recognizer,
    input: &RecognitionInput,
    stop: &AtomicBool,
    governor: &Governor,
    progress: &dyn Fn(u64),
) -> Result<(), String> {
    recognizer.new_session()?;
    // 縮退中に供給した音声の長さ（実時間と比べる）。
    let mut paced = Duration::ZERO;
    let mut pace_from = Instant::now();
    let mut gate = |seconds: Duration| -> bool {
        loop {
            if stop.load(Ordering::Acquire) {
                return false;
            }
            match governor.throttle() {
                BatchThrottle::Full => {
                    paced = Duration::ZERO;
                    pace_from = Instant::now();
                    return true;
                }
                BatchThrottle::Reduced => {
                    if pace_from.elapsed() >= paced {
                        paced += seconds;
                        return true;
                    }
                }
                BatchThrottle::Waiting => {
                    paced = Duration::ZERO;
                    pace_from = Instant::now();
                }
            }
            std::thread::sleep(POLL.min(Duration::from_millis(50)));
        }
    };
    match input {
        // 一括処理は毎回新しい文書で最初から始める。
        RecognitionInput::Continued { .. } => {
            return Err("一括処理は音声の途中から始められません。".into());
        }
        RecognitionInput::Samples(samples) => {
            let mut done = 0u64;
            for piece in samples.chunks(asr_adapter::SAMPLE_RATE) {
                #[allow(clippy::cast_precision_loss)]
                let seconds =
                    Duration::from_secs_f64(piece.len() as f64 / asr_adapter::SAMPLE_RATE as f64);
                if !gate(seconds) {
                    return Ok(());
                }
                recognizer.feed(piece.to_vec())?;
                done += piece.len() as u64;
                progress(done);
            }
        }
        RecognitionInput::File(source) | RecognitionInput::FileRange { source, .. } => {
            let mut reader = audio::open_source(source).map_err(|e| e.to_string())?;
            let rate = reader.sample_rate();
            let mut feeder =
                crate::recognition::FileFeeder::new(recognizer, rate, reader.channels())?;
            let (mut position, mut raw) = (0u64, Vec::new());
            loop {
                if !gate(Duration::from_secs(1)) {
                    return Ok(());
                }
                raw.clear();
                let n = reader
                    .read_at(position, rate as usize, &mut raw)
                    .map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                position += n as u64;
                feeder.feed(recognizer, &raw)?;
                progress(position);
            }
            feeder.finish(recognizer)?;
        }
    }
    Ok(())
}

impl Core {
    pub(crate) fn batch_event(&self) -> contract::CoreEvent {
        contract::CoreEvent::BatchChanged {
            batch: self.batch.clone(),
        }
    }

    /// バッチの表示を更新する（変わったときだけイベント。数が変わればステータスも）。
    pub(crate) fn set_batch(&mut self, view: contract::BatchView) -> Vec<contract::CoreEvent> {
        if view == self.batch {
            return Vec::new();
        }
        let counts = |v: &contract::BatchView| batch_counts(v);
        let status_changed = counts(&view) != counts(&self.batch);
        self.batch = view;
        let mut events = vec![self.batch_event()];
        if status_changed {
            events.push(self.status_event());
        }
        events
    }
}

/// ステータスバーのバッチの数（処理中・待機・完了・総数）。
pub(crate) fn batch_counts(view: &contract::BatchView) -> (u32, u32, u32, u32) {
    use contract::BatchJobState as S;
    let count = |pred: &dyn Fn(S) -> bool| {
        u32::try_from(view.jobs.iter().filter(|j| pred(j.state)).count()).unwrap_or(u32::MAX)
    };
    (
        count(&|s| matches!(s, S::Running | S::Publishing)),
        count(&|s| matches!(s, S::Queued | S::Interrupted)),
        view.completed,
        view.total,
    )
}
