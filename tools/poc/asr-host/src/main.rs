//! P0-01 ASR接続の試作: `sherpa-embed-asr` の C ABI を Rust から呼び、配線を確かめる。
//!
//! ネイティブライブラリは実行時に読み込む（ビルド・CIにライブラリは要らない）。
//!
//! ```text
//! asr-host --lib <libsherpa_embed_asr.so|dll> --root <モデル配置ルート> --audio <wav>
//!          [--repeat N] [--gap-sec G] [--diar-audio <wav>] [--out report.json] [--skip-realtime]
//! ```
//!
//! 結果はJSONで標準出力（または `--out`）へ書く。

use asr_adapter::sys as ffi;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CString, c_void};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use events::{EventPoster, EventPump};
use serde_json::{Value, json};

use ffi::{Api, AsrConfig, AsrEngine, AsrEvent, owned, read_string};

const SAMPLE_RATE: usize = 16_000;
const CHUNK: usize = SAMPLE_RATE / 10; // 100 ms
const PROBE_UNSET: i32 = i32::MIN;

// ---------------------------------------------------------------------------
// コールバックで写し取るイベント（アプリ所有の値だけを持つ）

#[derive(Debug, Clone)]
struct OwnedEvent {
    kind: i32,
    text: Option<String>,
    raw_text: Option<String>,
    spk_id: Option<String>,
    t0: f64,
    t1: f64,
    speech_t0: f64,
    speech_t1: f64,
    char_times: Vec<f64>,
    correction_applied: i32,
    correction_options: Option<String>,
    thread: ThreadId,
    on_push_thread: bool,
    /// コールバックに入った時刻（計測開始から）。
    at: Duration,
    /// コールバック内での写し取りにかかった時間。
    copy_ns: u64,
    /// 破棄・リセット要求の後に届いたか。
    after_stop: bool,
}

/// コールバックの `user_data`。エンジンより長く生かす。
struct CallbackContext {
    api: &'static Api,
    engine: AtomicPtr<AsrEngine>,
    poster: EventPoster<OwnedEvent>,
    push_thread: Mutex<Option<ThreadId>>,
    start: Instant,
    /// 最初のFINALのコールバック内で呼んだ `asr_engine_flush` の戻り値。
    reentry_flush: AtomicI32,
    reentry_code: AtomicI32,
    stop_requested: AtomicBool,
    callbacks: AtomicU64,
}

unsafe extern "C" fn on_event(event: *const AsrEvent, user_data: *mut c_void) {
    let begin = Instant::now();
    // SAFETY: user_data は登録時に渡した CallbackContext（エンジン破棄後まで生存）。
    let ctx = unsafe { &*user_data.cast::<CallbackContext>() };
    ctx.callbacks.fetch_add(1, Ordering::AcqRel);
    // SAFETY: コールバック中、event と中の文字列・配列は有効。
    let e = unsafe { &*event };
    let char_times = if e.char_times.is_null() || e.char_count <= 0 {
        Vec::new()
    } else {
        // SAFETY: char_times は char_count 個（コールバック中のみ有効なのでここで写す）。
        unsafe { std::slice::from_raw_parts(e.char_times, e.char_count as usize) }.to_vec()
    };
    let current = thread::current().id();
    let on_push_thread = ctx
        .push_thread
        .lock()
        .ok()
        .and_then(|t| *t)
        .is_some_and(|t| t == current);
    // SAFETY: 各文字列は NULL か NUL 終端。
    let owned_event = unsafe {
        OwnedEvent {
            kind: e.kind,
            text: owned(e.text),
            raw_text: owned(e.raw_text),
            spk_id: owned(e.spk_id),
            t0: e.t0_sec,
            t1: e.t1_sec,
            speech_t0: e.speech_t0_sec,
            speech_t1: e.speech_t1_sec,
            char_times,
            correction_applied: e.correction_applied,
            correction_options: owned(e.correction_options),
            thread: current,
            on_push_thread,
            at: ctx.start.elapsed(),
            copy_ns: 0,
            after_stop: ctx.stop_requested.load(Ordering::Acquire),
        }
    };
    // 再入の確認: コールバック内から flush を呼ぶと拒否される（-1 / BUSY）はず。
    if e.kind == ffi::EVENT_FINAL
        && ctx
            .reentry_flush
            .compare_exchange(
                PROBE_UNSET,
                PROBE_UNSET + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    {
        let engine = ctx.engine.load(Ordering::Acquire);
        // SAFETY: engine はこのコールバックを呼んでいるエンジン。
        let rc = unsafe { (ctx.api.asr_engine_flush)(engine) };
        let code = unsafe { (ctx.api.asr_engine_last_error_code)(engine) };
        ctx.reentry_flush.store(rc, Ordering::Release);
        ctx.reentry_code.store(code, Ordering::Release);
    }
    let mut owned_event = owned_event;
    owned_event.copy_ns = begin.elapsed().as_nanos() as u64;
    ctx.poster.post(owned_event);
}

// ---------------------------------------------------------------------------
// エンジンの薄い包み

struct Engine {
    api: &'static Api,
    raw: *mut AsrEngine,
    ctx: Arc<CallbackContext>,
    pump: Option<EventPump<OwnedEvent>>,
    received: Arc<Mutex<Vec<OwnedEvent>>>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").finish_non_exhaustive()
    }
}

fn cstring(s: &str) -> CString {
    CString::new(s).expect("NULを含まない")
}

fn config(api: &Api) -> AsrConfig {
    let mut cfg = std::mem::MaybeUninit::<AsrConfig>::zeroed();
    // SAFETY: 大きさを渡して既定値で埋める。
    let rc =
        unsafe { (api.asr_config_init_sized)(cfg.as_mut_ptr(), size_of::<AsrConfig>() as i32) };
    assert!(rc > 0, "asr_config_init_sized: {rc}");
    // SAFETY: init が全欄を書いた（ゼロ初期化もしてある）。
    unsafe { cfg.assume_init() }
}

impl Engine {
    fn create(
        api: &'static Api,
        options: &str,
        diarization: bool,
    ) -> Result<(Self, Duration), String> {
        let mut cfg = config(api);
        cfg.enable_diarization = i32::from(diarization);
        let opts = cstring(options);
        let started = Instant::now();
        // SAFETY: cfg はこのスコープで有効。
        let raw = unsafe {
            (api.asr_engine_create_sized)(
                &raw const cfg,
                size_of::<AsrConfig>() as i32,
                opts.as_ptr(),
            )
        };
        let elapsed = started.elapsed();
        if raw.is_null() {
            return Err(format!(
                "asr_engine_create_sized が NULL を返しました（options: {options}）"
            ));
        }
        // SAFETY: raw は有効なエンジン。
        if unsafe { (api.asr_engine_is_ready)(raw) } == 0 {
            let message = unsafe { owned((api.asr_engine_last_error)(raw)) };
            unsafe { (api.asr_engine_destroy)(raw) };
            return Err(format!("エンジン未準備: {message:?}"));
        }
        let received = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&received);
        let pump = EventPump::new(
            move |event: OwnedEvent| sink.lock().expect("受信列").push(event),
            |_| eprintln!("イベント処理で panic"),
        )
        .map_err(|e| format!("配送スレッドを起動できません: {e}"))?;
        let ctx = Arc::new(CallbackContext {
            api,
            engine: AtomicPtr::new(raw),
            poster: pump.poster(),
            push_thread: Mutex::new(Some(thread::current().id())),
            start: Instant::now(),
            reentry_flush: AtomicI32::new(PROBE_UNSET),
            reentry_code: AtomicI32::new(0),
            stop_requested: AtomicBool::new(false),
            callbacks: AtomicU64::new(0),
        });
        // SAFETY: ctx は Engine が保持し、destroy の後まで生存する。
        unsafe {
            (api.asr_engine_set_callback)(raw, Some(on_event), Arc::as_ptr(&ctx).cast_mut().cast());
        }
        Ok((
            Self {
                api,
                raw,
                ctx,
                pump: Some(pump),
                received,
            },
            elapsed,
        ))
    }

    fn push(&self, samples: &[f32]) -> i32 {
        // SAFETY: samples は呼び出し中有効。
        unsafe { (self.api.asr_engine_push_pcm)(self.raw, samples.as_ptr(), samples.len() as i32) }
    }

    fn call(&self, f: unsafe extern "C" fn(*mut AsrEngine) -> i32) -> (i32, Duration) {
        let started = Instant::now();
        // SAFETY: raw は有効。
        let rc = unsafe { f(self.raw) };
        (rc, started.elapsed())
    }

    fn last_error(&self) -> Value {
        // SAFETY: raw は有効。
        let code = unsafe { (self.api.asr_engine_last_error_code)(self.raw) };
        let message = unsafe { owned((self.api.asr_engine_last_error)(self.raw)) };
        let name = unsafe { owned((self.api.asr_error_name)(code)) };
        json!({ "code": code, "name": name, "message": message })
    }

    fn json_out(f: impl Fn(*mut std::ffi::c_char, i32) -> i32) -> Value {
        read_string(f).map_or(Value::Null, |s| {
            serde_json::from_str(&s).unwrap_or(Value::String(s))
        })
    }

    /// 破棄し、破棄にかかった時間を返す。受信済みイベントは配送し切ってから返す。
    /// 3つ目は破棄から戻った後に来たコールバック数。
    fn destroy(mut self) -> (Duration, Vec<OwnedEvent>, u64) {
        self.ctx.stop_requested.store(true, Ordering::Release);
        let started = Instant::now();
        // SAFETY: raw は有効で、以後使わない。
        unsafe { (self.api.asr_engine_destroy)(self.raw) };
        let elapsed = started.elapsed();
        let at_return = self.ctx.callbacks.load(Ordering::Acquire);
        // 破棄から戻った後にコールバックが来ないか、少し待って確かめる。
        thread::sleep(Duration::from_millis(300));
        let late = self.ctx.callbacks.load(Ordering::Acquire) - at_return;
        if let Some(pump) = self.pump.take() {
            pump.close();
        }
        let events = std::mem::take(&mut *self.received.lock().expect("受信列"));
        (elapsed, events, late)
    }

    fn snapshot(&self) -> Vec<OwnedEvent> {
        self.received.lock().expect("受信列").clone()
    }
}

// ---------------------------------------------------------------------------
// 集計

fn stats(durations: &[Duration]) -> Value {
    if durations.is_empty() {
        return Value::Null;
    }
    let mut ms: Vec<f64> = durations.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
    ms.sort_by(f64::total_cmp);
    let pick = |q: f64| ms[((ms.len() - 1) as f64 * q).round() as usize];
    json!({
        "count": ms.len(),
        "total_ms": round(ms.iter().sum::<f64>()),
        "p50_ms": round(pick(0.5)),
        "p95_ms": round(pick(0.95)),
        "max_ms": round(pick(1.0)),
    })
}

fn round(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn summarize_events(events: &[OwnedEvent]) -> Value {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut threads: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let mut on_push: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for e in events {
        let name = ffi::event_type_name(e.kind);
        *counts.entry(name).or_default() += 1;
        threads
            .entry(name)
            .or_default()
            .insert(format!("{:?}", e.thread));
        let slot = on_push.entry(name).or_default();
        if e.on_push_thread {
            slot.0 += 1;
        } else {
            slot.1 += 1;
        }
    }
    let finals: Vec<&OwnedEvent> = events
        .iter()
        .filter(|e| e.kind == ffi::EVENT_FINAL)
        .collect();
    let ordered = finals.windows(2).all(|w| w[0].t0 <= w[1].t0);
    let char_times_ok = finals.iter().all(|e| {
        let n = e.raw_text.as_deref().map_or(0, |t| t.chars().count());
        e.char_times.is_empty() || e.char_times.len() == n
    });
    let char_times_monotonic = finals
        .iter()
        .all(|e| e.char_times.windows(2).all(|w| w[0] <= w[1]));
    let copy: Vec<Duration> = events
        .iter()
        .map(|e| Duration::from_nanos(e.copy_ns))
        .collect();
    json!({
        "counts": counts,
        "distinct_threads": threads.iter().map(|(k, v)| (*k, v.len())).collect::<BTreeMap<_, _>>(),
        "on_push_thread_vs_other": on_push.iter().map(|(k, (a, b))| (*k, json!({"push_thread": a, "other": b}))).collect::<BTreeMap<_, _>>(),
        "finals_ordered_by_t0": ordered,
        "char_times_len_matches_raw_text_chars": char_times_ok,
        "char_times_monotonic": char_times_monotonic,
        "callback_copy": stats(&copy),
        "finals": finals.iter().map(|e| json!({
            "t0": round(e.t0), "t1": round(e.t1),
            "speech_t0": round(e.speech_t0), "speech_t1": round(e.speech_t1),
            "text": e.text, "raw_text": e.raw_text, "spk_id": e.spk_id,
            "char_times": e.char_times.len(),
            "arrived_s": round(e.at.as_secs_f64()),
            "on_push_thread": e.on_push_thread,
        })).collect::<Vec<_>>(),
        "others": events.iter().filter(|e| e.kind != ffi::EVENT_FINAL && e.kind != ffi::EVENT_PARTIAL).map(|e| json!({
            "type": ffi::event_type_name(e.kind),
            "t0": round(e.t0), "t1": round(e.t1),
            "text": e.text.as_deref().map(|t| t.chars().take(80).collect::<String>()),
            "correction_applied": e.correction_applied,
            "correction_options": e.correction_options,
            "arrived_s": round(e.at.as_secs_f64()),
            "on_push_thread": e.on_push_thread,
        })).collect::<Vec<_>>(),
    })
}

// ---------------------------------------------------------------------------
// シナリオ

struct Setup {
    api: &'static Api,
    root: PathBuf,
    audio: Vec<f32>,
    diarization: bool,
}

impl Setup {
    fn options(&self, extra: &str) -> String {
        format!("root={};{extra}", self.root.display())
    }

    fn options_dump(&self, extra: &str) -> Value {
        let cfg = config(self.api);
        let opts = cstring(&self.options(extra));
        let text = read_string(|out, len| unsafe {
            (self.api.asr_options_dump)(&raw const cfg, opts.as_ptr(), out, len)
        });
        text.map_or(Value::Null, |s| {
            serde_json::from_str(&s).unwrap_or(Value::String(s))
        })
    }
}

/// 音声を流して確定まで待つ。`realtime` なら100 msごとに実時間で供給する。
fn stream(setup: &Setup, label: &str, extra: &str, realtime: bool) -> Result<Value, String> {
    let (engine, create_time) =
        Engine::create(setup.api, &setup.options(extra), setup.diarization)?;
    let started = Instant::now();
    let mut push_times = Vec::new();
    let mut push_errors = 0;
    for (i, chunk) in setup.audio.chunks(CHUNK).enumerate() {
        let t = Instant::now();
        if engine.push(chunk) != 0 {
            push_errors += 1;
        }
        push_times.push(t.elapsed());
        if realtime {
            let due = Duration::from_secs_f64((i + 1) as f64 * CHUNK as f64 / SAMPLE_RATE as f64);
            if let Some(wait) = due.checked_sub(started.elapsed()) {
                thread::sleep(wait);
            }
        }
    }
    let push_done = started.elapsed();
    let pending_before_flush = unsafe { (setup.api.asr_engine_pending_sec)(engine.raw) };
    let (flush_rc, flush_time) = engine.call(setup.api.asr_engine_flush);
    let (drain_rc, drain_time) = engine.call(setup.api.asr_engine_drain);
    let total = started.elapsed();
    // コールバックが配送し切るのを待つ。
    while engine.pump.as_ref().is_some_and(|p| p.pending() > 0) {
        thread::sleep(Duration::from_millis(5));
    }
    let api = setup.api;
    let raw = engine.raw;
    let stats_json = Engine::json_out(|o, l| unsafe { (api.asr_engine_stats_json)(raw, o, l) });
    let rtf = unsafe { (api.asr_engine_rtf)(raw) };
    let warnings = read_string(|o, l| unsafe { (api.asr_engine_init_warnings)(raw, o, l) });
    let features = features(&engine);
    let events = engine.snapshot();
    let reentry = (
        engine.ctx.reentry_flush.load(Ordering::Acquire),
        engine.ctx.reentry_code.load(Ordering::Acquire),
    );
    let audio_sec = setup.audio.len() as f64 / SAMPLE_RATE as f64;

    // 実時間供給時: Finalの発話終端（音声時刻）から到着までの遅れ。
    let latency: Vec<Duration> = if realtime {
        events
            .iter()
            .filter(|e| e.kind == ffi::EVENT_FINAL)
            .filter_map(|e| {
                // 計測起点の差（エンジン作成→供給開始）を補正する。
                let arrived = e.at.checked_sub(started.duration_since(engine.ctx.start))?;
                arrived.checked_sub(Duration::from_secs_f64(e.speech_t1.max(0.0)))
            })
            .collect()
    } else {
        Vec::new()
    };
    let (destroy_time, late, after_return) = engine.destroy();
    Ok(json!({
        "label": label,
        "options": extra,
        "realtime": realtime,
        "create_ms": round(create_time.as_secs_f64() * 1000.0),
        "audio_sec": round(audio_sec),
        "push": stats(&push_times),
        "push_errors": push_errors,
        "push_phase_s": round(push_done.as_secs_f64()),
        "pending_sec_before_flush": round(pending_before_flush),
        "flush": { "rc": flush_rc, "ms": round(flush_time.as_secs_f64() * 1000.0) },
        "drain": { "rc": drain_rc, "ms": round(drain_time.as_secs_f64() * 1000.0) },
        "wall_s": round(total.as_secs_f64()),
        "rtf_engine": round(rtf),
        "rtf_wall": round(total.as_secs_f64() / audio_sec),
        "final_latency_after_speech_end": stats(&latency),
        "reentry_flush_in_callback": { "rc": reentry.0, "last_error_code": reentry.1 },
        "destroy_ms": round(destroy_time.as_secs_f64() * 1000.0),
        "events_after_destroy_call": late.iter().filter(|e| e.after_stop).count(),
        "callbacks_after_destroy_returned": after_return,
        "events": summarize_events(&events),
        "init_warnings": warnings,
        "stats_json": stats_json,
        "features": features,
    }))
}

/// ホットワード・Final編集・エクスポート・話者一覧などの配線。
fn features(engine: &Engine) -> Value {
    let api = engine.api;
    let raw = engine.raw;
    let terms = cstring("議事録\n落石:2.0");
    let set_hotwords = unsafe { (api.asr_engine_set_hotwords)(raw, terms.as_ptr()) };
    let hotwords = Engine::json_out(|o, l| unsafe { (api.asr_engine_hotwords_json)(raw, o, l) });
    let first_final = engine
        .snapshot()
        .into_iter()
        .find(|e| e.kind == ffi::EVENT_FINAL);
    let edit = first_final.map(|f| {
        let text = cstring("今月十日の議事録。");
        let mut added = vec![0u8; 4096];
        let rc = unsafe {
            (api.asr_engine_edit_final)(
                raw,
                f.speech_t0,
                f.speech_t1,
                text.as_ptr(),
                1,
                added.as_mut_ptr().cast(),
                added.len() as i32,
            )
        };
        let added =
            String::from_utf8_lossy(&added[..added.iter().position(|b| *b == 0).unwrap_or(0)])
                .into_owned();
        json!({ "rc": rc, "added": added, "error": (rc < 0).then(|| engine.last_error()) })
    });
    let export = |format: &str| {
        let f = cstring(format);
        read_string(|o, l| unsafe { (api.asr_engine_export)(raw, f.as_ptr(), o, l) })
    };
    let export_json =
        export("json").map(|s| serde_json::from_str::<Value>(&s).unwrap_or(Value::String(s)));
    let export_txt = export("txt");
    let speakers = Engine::json_out(|o, l| unsafe { (api.asr_engine_speakers_json)(raw, o, l) });
    let rename = {
        let id = cstring("spk_0");
        let name = cstring("Aさん");
        unsafe { (api.asr_engine_rename_speaker)(raw, id.as_ptr(), name.as_ptr()) }
    };
    json!({
        "set_hotwords_rc": set_hotwords,
        "hotwords": hotwords,
        "edit_final": edit,
        "export_json": export_json,
        "export_txt": export_txt,
        "speakers": speakers,
        "rename_speaker_rc": rename,
        "voiceprint_available": unsafe { (api.asr_engine_voiceprint_available)(raw) },
    })
}

/// 供給途中で止める: `destroy` または `reset` の所要時間と遅延イベント。
fn cancel(setup: &Setup, label: &str, extra: &str, how: &str) -> Result<Value, String> {
    let (engine, _) = Engine::create(setup.api, &setup.options(extra), false)?;
    // 音声の6割を一気に流してキューを積む。
    let cut = setup.audio.len() * 6 / 10;
    for chunk in setup.audio[..cut].chunks(CHUNK) {
        engine.push(chunk);
    }
    let pending = unsafe { (setup.api.asr_engine_pending_sec)(engine.raw) };
    let before = engine.snapshot().len();
    let callbacks_before = engine.ctx.callbacks.load(Ordering::Acquire);
    let result = if how == "destroy" {
        let (time, events, after_return) = engine.destroy();
        json!({
            "stop_ms": round(time.as_secs_f64() * 1000.0),
            "events_before_stop": before,
            "events_during_stop": events.iter().filter(|e| e.after_stop).count(),
            "finals_during_stop": events.iter().filter(|e| e.after_stop && e.kind == ffi::EVENT_FINAL).count(),
            "callbacks_after_destroy_returned": after_return,
            "callbacks_before_stop": callbacks_before,
        })
    } else {
        engine.ctx.stop_requested.store(true, Ordering::Release);
        let (rc, time) = engine.call(setup.api.asr_engine_reset);
        let after_reset = engine.ctx.callbacks.load(Ordering::Acquire);
        let reset_returned = engine.ctx.start.elapsed();
        // reset 後に供給を再開しても動くか（残り4割）。
        for chunk in setup.audio[cut..].chunks(CHUNK) {
            engine.push(chunk);
        }
        let (flush_rc, _) = engine.call(setup.api.asr_engine_flush);
        let (drain_rc, _) = engine.call(setup.api.asr_engine_drain);
        let (_, events, _) = engine.destroy();
        let during: Vec<&OwnedEvent> = events
            .iter()
            .filter(|e| e.after_stop && e.at <= reset_returned)
            .collect();
        let resumed: Vec<&OwnedEvent> = events.iter().filter(|e| e.at > reset_returned).collect();
        json!({
            "reset_rc": rc,
            "stop_ms": round(time.as_secs_f64() * 1000.0),
            "events_before_stop": before,
            "callbacks_during_reset": after_reset - callbacks_before,
            "finals_during_reset": during.iter().filter(|e| e.kind == ffi::EVENT_FINAL).map(|e| round(e.t0)).collect::<Vec<_>>(),
            "resume_after_reset": { "flush_rc": flush_rc, "drain_rc": drain_rc },
            "finals_after_resume": resumed.iter().filter(|e| e.kind == ffi::EVENT_FINAL).map(|e| round(e.t0)).collect::<Vec<_>>(),
        })
    };
    Ok(
        json!({ "label": label, "options": extra, "how": how, "pending_sec_at_stop": round(pending), "result": result }),
    )
}

// ---------------------------------------------------------------------------

fn decode(api: &Api, path: &Path) -> Result<(Vec<f32>, Value), String> {
    let p = cstring(&path.to_string_lossy());
    let mut samples: *mut f32 = ptr::null_mut();
    let (mut frames, mut channels, mut rate) = (0i64, 0i32, 0i32);
    let mut format = [0u8; 32];
    let mut err = [0u8; 512];
    let rc = unsafe {
        (api.asr_audio_decode_file)(
            p.as_ptr(),
            &raw mut samples,
            &raw mut frames,
            &raw mut channels,
            &raw mut rate,
            format.as_mut_ptr().cast(),
            format.len() as i32,
            err.as_mut_ptr().cast(),
            err.len() as i32,
        )
    };
    let text = |b: &[u8]| {
        String::from_utf8_lossy(&b[..b.iter().position(|x| *x == 0).unwrap_or(b.len())])
            .into_owned()
    };
    if rc != 0 {
        return Err(format!("decode {}: rc={rc} {}", path.display(), text(&err)));
    }
    let n = (frames * i64::from(channels)) as usize;
    // SAFETY: ライブラリが確保した n 個の float。写してから解放する。
    let interleaved = unsafe { std::slice::from_raw_parts(samples, n) }.to_vec();
    unsafe { (api.asr_buffer_free)(samples.cast()) };
    if rate as usize != SAMPLE_RATE {
        return Err(format!("PoCは16 kHzのみ対応（{rate} Hz）"));
    }
    let ch = channels.max(1) as usize;
    let mono = interleaved
        .chunks(ch)
        .map(|f| f.iter().sum::<f32>() / ch as f32)
        .collect();
    Ok((
        mono,
        json!({ "format": text(&format), "frames": frames, "channels": channels, "sample_rate": rate }),
    ))
}

#[derive(Debug)]
struct Args {
    lib: PathBuf,
    root: PathBuf,
    audio: PathBuf,
    repeat: usize,
    gap_sec: f64,
    realtime: bool,
    diar_audio: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut lib = None;
    let mut root = None;
    let mut audio = None;
    let mut repeat = 1;
    let mut gap_sec = 1.0;
    let mut realtime = true;
    let mut diar_audio = None;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{a} の値がありません"));
        match a.as_str() {
            "--lib" => lib = Some(PathBuf::from(value()?)),
            "--root" => root = Some(PathBuf::from(value()?)),
            "--audio" => audio = Some(PathBuf::from(value()?)),
            "--repeat" => repeat = value()?.parse().map_err(|e| format!("--repeat: {e}"))?,
            "--gap-sec" => gap_sec = value()?.parse().map_err(|e| format!("--gap-sec: {e}"))?,
            "--out" => drop(value()?), // main が読む
            "--skip-realtime" => realtime = false,
            "--diar-audio" => diar_audio = Some(PathBuf::from(value()?)),
            other => return Err(format!("不明な引数: {other}")),
        }
    }
    Ok(Args {
        lib: lib.ok_or("--lib が必要です")?,
        root: root.ok_or("--root が必要です")?,
        audio: audio.ok_or("--audio が必要です")?,
        repeat,
        gap_sec,
        realtime,
        diar_audio,
    })
}

fn run() -> Result<Value, String> {
    let args = parse_args()?;
    let api: &'static Api = Box::leak(Box::new(Api::load(&args.lib)?));

    let version = unsafe { owned((api.asr_version)()) };
    let event_size = unsafe { (api.asr_event_struct_size)() };
    let config_size = unsafe { (api.asr_config_struct_size)() };
    let abi = json!({
        "library_version": version,
        "header_version": ffi::HEADER_VERSION,
        "event_struct_size": { "native": event_size, "rust": size_of::<AsrEvent>() },
        "config_struct_size": { "native": config_size, "rust": size_of::<AsrConfig>() },
        "match": event_size as usize == size_of::<AsrEvent>() && config_size as usize == size_of::<AsrConfig>(),
        "diarization_available": unsafe { (api.asr_diarization_available)() },
        "seal_available": unsafe { (api.asr_seal_available)() },
    });
    if abi["match"] != json!(true) {
        return Ok(json!({ "abi": abi, "error": "構造体の大きさが一致しません" }));
    }
    let root = cstring(&args.root.to_string_lossy());
    let bundle = {
        let mut missing = vec![0u8; 8192];
        let count = unsafe {
            (api.asr_bundle_check)(
                root.as_ptr(),
                missing.as_mut_ptr().cast(),
                missing.len() as i32,
            )
        };
        let end = missing.iter().position(|b| *b == 0).unwrap_or(0);
        json!({ "missing_count": count, "missing": String::from_utf8_lossy(&missing[..end]) })
    };

    let (clip, audio_info) = decode(api, &args.audio)?;
    let gap = vec![0.0f32; (args.gap_sec * SAMPLE_RATE as f64) as usize];
    let mut audio = Vec::new();
    for _ in 0..args.repeat {
        audio.extend_from_slice(&clip);
        audio.extend_from_slice(&gap);
    }
    let setup = Setup {
        api,
        root: args.root.clone(),
        audio,
        diarization: false,
    };

    let common = "emit_partials=1;llm_context=1;correction_suggest=1";
    let pw1 = format!("{common};parallel_workers=1");
    let pw3 = format!("{common};parallel_workers=3");
    let mut runs = vec![
        stream(&setup, "pw1-fast", &pw1, false)?,
        stream(&setup, "pw3-fast", &pw3, false)?,
    ];
    if args.realtime {
        runs.push(stream(&setup, "pw1-realtime", &pw1, true)?);
        runs.push(stream(&setup, "pw3-realtime", &pw3, true)?);
    }
    // 話者分離あり（別音声を指定したとき）: SPEAKER/TURN/RELABEL と話者一覧・改名の配線。
    if let Some(path) = &args.diar_audio {
        let (diar_audio, _) = decode(api, path)?;
        let diar = Setup {
            api,
            root: args.root.clone(),
            audio: diar_audio,
            diarization: true,
        };
        runs.push(stream(&diar, "pw3-diarization-host", &pw3, false)?);
        runs.push(stream(
            &diar,
            "pw3-diarization-native",
            &format!("{pw3};diarization_backend=native"),
            false,
        )?);
    }
    let cancels = vec![
        cancel(&setup, "pw3-destroy", &pw3, "destroy")?,
        cancel(&setup, "pw1-destroy", &pw1, "destroy")?,
        cancel(&setup, "pw3-reset", &pw3, "reset")?,
    ];
    Ok(json!({
        "abi": abi,
        "bundle_check": bundle,
        "audio": { "source": args.audio, "decoded": audio_info, "repeat": args.repeat, "gap_sec": args.gap_sec, "total_sec": round(setup.audio.len() as f64 / SAMPLE_RATE as f64) },
        "effective_options": { "default": setup.options_dump(""), "pw1": setup.options_dump(&pw1) },
        "host": { "os": std::env::consts::OS, "arch": std::env::consts::ARCH, "cpus": thread::available_parallelism().map_or(0, usize::from) },
        "runs": runs,
        "cancel": cancels,
    }))
}

fn main() {
    let out = std::env::args()
        .skip_while(|a| a != "--out")
        .nth(1)
        .map(PathBuf::from);
    match run() {
        Ok(report) => {
            let text = serde_json::to_string_pretty(&report).expect("JSON");
            match out {
                Some(path) => std::fs::write(&path, text).expect("書き込み"),
                None => println!("{text}"),
            }
        }
        Err(e) => {
            eprintln!("asr-host: {e}");
            std::process::exit(1);
        }
    }
}
