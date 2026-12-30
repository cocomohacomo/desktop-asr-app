//! 録音の流れ: 音源 → 録音ジャーナル（永続化境界）＋ 16 kHz mono → ASR。
//!
//! 専用スレッドで音源から読み、受け取った音声はまずジャーナルへ渡す。永続化は一定間隔で行い、
//! 失敗しても録音は続ける（音声はメモリに保持して再試行, AT-003）。ASR への供給は呼び出し側の
//! 詰まらない関数（`LiveEngine::feed` など）で行い、永続化を待たせない。

use messages::tr;
use std::fs::File;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::journal::{JournalFormat, JournalWriter, Storage, merge_part};
use crate::resample::Converter;
use crate::{AudioError, IoFailure};

const SILENCE_CHUNK_FRAMES: usize = 8_192;
const EMERGENCY_CHUNK_SAMPLES: usize = 262_144;

/// 音源の読み取り結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceRead {
    /// 読めた（0 件のこともある）。
    Ok,
    /// 音源が終わった（ファイルの末尾など）。
    Ended,
    /// 音源が使えなくなった（デバイスが外れた等）。取得済みの音声は保全する。
    Failed(String),
}

/// 音源からの知らせの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceNoticeKind {
    /// 一部の入力を使えなくなった。
    Lost,
    /// 使えなくなっていた入力が戻った。
    Restored,
    /// 受け取りが間に合わず、一部の入力が欠けた（無音で埋めた）。
    Dropped,
}

/// 音源からの知らせ（複数の入力の一部だけに起きたこと）。録音は続いている。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceNotice {
    pub kind: SourceNoticeKind,
    pub message: String,
}

/// 録音の音源（マイク・テスト用の音声など）。
pub trait Source: Send {
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> u16;
    fn device_name(&self) -> Option<String> {
        None
    }
    /// 届いている音声（インターリーブ）を `out` へ追記する。無ければ最大 `wait` 待つ。
    fn read(&mut self, out: &mut Vec<f32>, wait: Duration) -> SourceRead;
    /// 取得を止める。以後の `read` は残りを返し、尽きたら `Ended`。
    fn stop(&mut self);
    /// 受け取りが間に合わず捨てられたフレーム数（累計）。録音はその分を無音で埋めて時間軸を保つ。
    fn dropped_frames(&self) -> u64 {
        0
    }
    /// まだ渡していない知らせ（古い順に 1 つずつ）。
    fn take_notice(&mut self) -> Option<SourceNotice> {
        None
    }
}

/// 録音の設定。
#[derive(Debug, Clone)]
pub struct RecorderConfig {
    pub journal_path: PathBuf,
    /// 永続化（`fsync`）の間隔。
    pub persist_interval: Duration,
    /// ジャーナルに記録する開始時刻（UNIX ミリ秒）。
    pub created_ms: u64,
    /// ディスクに書けない間にメモリへ持つ音声の上限。超えたら録音を止める（黙って捨てない）。
    pub max_unsaved: Duration,
    /// Hard memory ceiling for PCM retained after a persistence failure.
    pub max_unsaved_bytes: usize,
    /// 録音先に書けないとき、続きを書く退避先（録音先とは別の場所）。無ければメモリに持つだけ。
    pub emergency_dir: Option<PathBuf>,
    /// 録音先に書けない状態がこれだけ続いたら退避先へ切り替える。
    pub spill_after: Duration,
    /// ASR へ渡す音声のチャンネルを分けたままにする（2 チャンネル以上のとき。既定は mono）。
    pub keep_channels: bool,
    /// 音源が使えなくなっても録音を終えない（デバイスの抜き差し・既定の切り替え）。
    /// 一時停止して [`RecorderEvent::SourceLost`] を送り、[`SourceSlot::offer`] で新しい音源を
    /// 受け取ったら、音を検出したところで自動で再開する。`false` なら従来どおり終える。
    pub survive_source_loss: bool,
}

impl RecorderConfig {
    pub fn new(journal_path: impl Into<PathBuf>) -> Self {
        Self {
            journal_path: journal_path.into(),
            persist_interval: Duration::from_millis(100),
            max_unsaved: Duration::from_secs(5 * 60),
            max_unsaved_bytes: 512 * 1024 * 1024,
            emergency_dir: None,
            spill_after: Duration::from_secs(10),
            keep_channels: false,
            survive_source_loss: false,
            created_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
        }
    }
}

/// 録音スレッドから届く知らせ。
#[derive(Debug, Clone, PartialEq)]
pub enum RecorderEvent {
    /// 取得済み・永続化済みの境界（音源のフレーム数）。永続化のたびに届く。
    Progress { captured: u64, persisted: u64 },
    /// 永続化に失敗した（録音は続く）。同じ失敗が続く間は1回だけ届く。
    PersistFailed { failure: IoFailure, message: String },
    /// 失敗の後、永続化できるようになった。
    PersistRecovered,
    /// 音源が使えなくなった。録音はここで終わり、続いて `Stopped` が届く。
    SourceFailed(String),
    /// 受け取りが間に合わず入力が欠けた（その分は無音で埋めた）。`at` は欠けた位置（フレーム）。
    InputOverrun { at: u64, frames: u64 },
    /// 録音先に書けないため、`at` フレーム目からの続きを退避先 `path` へ書き始めた。
    Spilled { path: PathBuf, at: u64 },
    /// ディスクに書けないまま、メモリに持てる上限に達した。録音を止める（続いて `Stopped`）。
    UnsavedLimit { frames: u64 },
    /// 音源が使えなくなり、一時停止した（`survive_source_loss` のとき）。録音は続いており、
    /// 新しい音源を [`SourceSlot::offer`] で渡すと、音を検出したところで再開する。
    SourceLost(String),
    /// 渡された新しい音源で入力を受け始めた（まだ一時停止中。音を検出したら `AutoResumed`）。
    SourceRestored { device: Option<String> },
    /// 音源の一部を使えなくなった・戻った（録音は続いている）。
    SourceNotice(SourceNotice),
    /// 一時停止中に音を検出し、自動で再開した（直前の短い音も含めて書いた）。
    AutoResumed,
    /// 録音が終わった。
    Stopped(RecordedAudio),
}

/// 録音器へ新しい音源を渡す口（別スレッドからデバイスを開き直して渡す）。
#[derive(Clone, Default)]
pub struct SourceSlot(Arc<std::sync::Mutex<Option<Box<dyn Source>>>>);

impl std::fmt::Debug for SourceSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SourceSlot").finish_non_exhaustive()
    }
}

impl SourceSlot {
    /// 新しい音源を渡す（録音ファイルの形式へは録音器が合わせる）。前に渡してまだ使っていない音源は止めて捨てる。
    pub fn offer(&self, source: Box<dyn Source>) {
        let previous = match self.0.lock() {
            Ok(mut slot) => slot.replace(source),
            Err(poisoned) => poisoned.into_inner().replace(source),
        };
        if let Some(mut previous) = previous {
            previous.stop();
        }
    }

    fn take(&self) -> Option<Box<dyn Source>> {
        match self.0.lock() {
            Ok(mut slot) => slot.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        }
    }
}

/// 音源を失った後、新しい音源が来るまでの代わり（何も出さない。止めれば終わる）。
struct NoInput {
    rate: u32,
    channels: u16,
    ended: bool,
}

impl Source for NoInput {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn read(&mut self, _out: &mut Vec<f32>, wait: Duration) -> SourceRead {
        if self.ended {
            return SourceRead::Ended;
        }
        thread::sleep(wait);
        SourceRead::Ok
    }
    fn stop(&mut self) {
        self.ended = true;
    }
}

fn duration_frames(duration: Duration, rate: u32) -> u64 {
    u64::try_from(duration.as_millis() * u128::from(rate) / 1000).unwrap_or(u64::MAX)
}

/// 自動で再開する音の大きさ（RMS）。内蔵マイクの部屋の雑音より大きく、普通の話し声より小さい。
const RESUME_RMS: f32 = 0.02;
/// この長さだけ音が続いたら再開する（クリック音などで再開しない）。
const RESUME_AFTER: Duration = Duration::from_millis(100);
/// 再開するとき、直前のこの長さも書く（話し始めを切らない）。
const RESUME_PREROLL: Duration = Duration::from_millis(300);

/// 終わった録音。
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedAudio {
    pub path: PathBuf,
    pub format: JournalFormat,
    pub captured: u64,
    pub persisted: u64,
    /// 永続化できなかった末尾（ジャーナルを開いたまま持つ）。無ければ全量がジャーナルにある。
    /// 捨てずに持ち続け、書けるようになったら [`UnsavedTail::retry`] でジャーナルへ書き足す。
    pub unsaved: Option<UnsavedTail>,
    /// 入力が欠けて無音で埋めた区間（開始フレーム, フレーム数）。空なら欠落なし。
    pub gaps: Vec<(u64, u64)>,
}

/// 入力の欠落の記録（録音ファイルの隣の `.gaps`。1 行に「開始フレーム フレーム数」）。
/// 異常終了の後の復旧でも欠落の位置を示せるよう、欠落のたびに追記して `fsync` する。
pub fn gaps_path(journal: &Path) -> PathBuf {
    journal.with_extension("gaps")
}

/// 欠落の記録の行数の上限。毎秒欠けても 12 日分で、これを超えるのは壊れたファイル。
const MAX_GAP_LINES: usize = 1 << 20;
/// 1 行の長さの上限（`u64` 2 つと空白・改行で 42 文字）。
const MAX_GAP_LINE_BYTES: u64 = 64;

/// 記録された欠落（サイドカーが無ければ空）。続いている欠落は 1 つにまとめる。
///
/// 破損した行・重複・逆順・範囲オーバーフロー・多すぎる行は欠落情報の喪失につながるため、
/// 黙って読み飛ばさず `InvalidData` として呼び出し元へ返す。1 行ずつ読み、壊れた大きなファイルを
/// 丸ごとメモリへ載せない。
pub fn read_gaps(journal: &Path) -> std::io::Result<Vec<(u64, u64)>> {
    use std::io::{BufRead, Read};

    let path = gaps_path(journal);
    let mut reader = match std::fs::File::open(&path) {
        Ok(file) => std::io::BufReader::new(file),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut gaps: Vec<(u64, u64)> = Vec::new();
    let mut previous_end = 0_u64;
    let mut line = String::new();
    for number in 1.. {
        let invalid = || {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("{}:{number}: invalid recording gap entry", path.display()),
            )
        };
        line.clear();
        let read = (&mut reader)
            .take(MAX_GAP_LINE_BYTES)
            .read_line(&mut line)?;
        if read == 0 {
            break;
        }
        if number > MAX_GAP_LINES || (read as u64 == MAX_GAP_LINE_BYTES && !line.ends_with('\n')) {
            return Err(invalid());
        }
        let mut fields = line.split_whitespace();
        let mut field = || fields.next().and_then(|v| v.parse::<u64>().ok());
        let (Some(at), Some(frames)) = (field(), field()) else {
            return Err(invalid());
        };
        if fields.next().is_some() || frames == 0 || at < previous_end {
            return Err(invalid());
        }
        let end = at.checked_add(frames).ok_or_else(invalid)?;
        match gaps.last_mut() {
            Some(last) if at == previous_end => last.1 += frames,
            _ => gaps.push((at, frames)),
        }
        previous_end = end;
    }
    Ok(gaps)
}

/// Read gap metadata and verify every missing range lies inside the recovered PCM prefix.
/// A stale or truncated journal must never make an out-of-range gap look trustworthy.
pub fn read_gaps_within_frames(
    journal: &Path,
    recovered_frames: u64,
) -> std::io::Result<Vec<(u64, u64)>> {
    let gaps = read_gaps(journal)?;
    for (at, frames) in &gaps {
        let end = at.checked_add(*frames).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "recording gap range overflows",
            )
        })?;
        if *at >= recovered_frames || end > recovered_frames {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "recording gap range {at}..{end} exceeds recovered audio length {recovered_frames}"
                ),
            ));
        }
    }
    Ok(gaps)
}

fn append_gap(journal: &Path, at: u64, frames: u64) -> std::io::Result<()> {
    use std::io::Write;
    let path = gaps_path(journal);
    let (mut file, created) = match std::fs::OpenOptions::new()
        .append(true)
        .create_new(true)
        .open(&path)
    {
        Ok(file) => (file, true),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            (std::fs::OpenOptions::new().append(true).open(&path)?, false)
        }
        Err(error) => return Err(error),
    };
    writeln!(file, "{at} {frames}")?;
    file.sync_all()?;
    if created && let ParentSync::Unconfirmed(reason) = sync_gap_parent(&path)? {
        // 録音は止めない（中身は sync 済み、時間軸は無音で保全済み）。保証できないことだけを記す。
        eprintln!(
            "audio: 入力欠落の記録（{}）のフォルダへの登録を永続化できたか確かめられません: {reason}",
            path.display()
        );
    }
    Ok(())
}

/// 新しく作ったファイルの、親フォルダへの登録（ディレクトリエントリ）の永続化の結果
/// （GPT-ROBUST-004A）。
///
/// - Unix: 親フォルダを開いて `fsync`。失敗は `Err`。成功で `Synced`。
/// - Windows: 親フォルダを `FILE_FLAG_BACKUP_SEMANTICS` で書き込み可能に開き
///   `FlushFileBuffers`（std の `sync_all`）。NTFS はメタデータをジャーナルで守るが、
///   フラッシュできたときだけ `Synced`。開けない・フラッシュを拒まれたら `Unconfirmed`
///   （成功とは言わない）。停電後に中身と一覧が食い違わないことは実機で確かめる項目。
#[derive(Debug, PartialEq, Eq)]
enum ParentSync {
    Synced,
    #[cfg_attr(unix, allow(dead_code))] // Unix では失敗は Err で返す
    Unconfirmed(String),
}

fn gap_parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

#[cfg(unix)]
fn sync_gap_parent(path: &Path) -> std::io::Result<ParentSync> {
    std::fs::File::open(gap_parent(path))?.sync_all()?;
    Ok(ParentSync::Synced)
}

#[cfg(windows)]
#[allow(clippy::unnecessary_wraps)] // Unix 版と同じ形にする
fn sync_gap_parent(path: &Path) -> std::io::Result<ParentSync> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let flushed = std::fs::OpenOptions::new()
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(gap_parent(path))
        .and_then(|dir| dir.sync_all());
    Ok(match flushed {
        Ok(()) => ParentSync::Synced,
        Err(error) => ParentSync::Unconfirmed(error.to_string()),
    })
}

#[cfg(not(any(unix, windows)))]
#[allow(clippy::unnecessary_wraps)]
fn sync_gap_parent(_path: &Path) -> std::io::Result<ParentSync> {
    Ok(ParentSync::Unconfirmed(
        tr!("audioRecorder.syncGapParent").into(),
    ))
}

/// 退避ジャーナルの名前: `<録音の名前>.from-<開始フレーム>.jrn`。
pub fn emergency_part_path(dir: &Path, journal: &Path, start: u64) -> PathBuf {
    let stem = journal
        .file_stem()
        .map_or_else(|| "recording".into(), |s| s.to_string_lossy().into_owned());
    dir.join(format!("{stem}.from-{start}.jrn"))
}

/// 退避先にある退避ジャーナル（パス, 元の録音の名前, 開始フレーム）。
pub fn emergency_parts(dir: &Path) -> Vec<(PathBuf, String, u64)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(PathBuf, String, u64)> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_name()?.to_str()?.strip_suffix(".jrn")?.to_owned();
            let (stem, start) = name.rsplit_once(".from-")?;
            Some((path.clone(), stem.to_owned(), start.parse().ok()?))
        })
        .collect();
    found.sort_by(|a, b| (&a.1, a.2).cmp(&(&b.1, b.2)));
    found
}

/// ジャーナルへ書けなかった録音の末尾。書けるまで何度でも試せる。
/// 退避先に書いた続き（`part`）があれば、それを録音ファイルへ統合してから閉じる。
pub struct UnsavedTail<S: Storage = std::fs::File>(Arc<Mutex<Option<TailState<S>>>>);

struct TailState<S: Storage> {
    main: JournalWriter<S>,
    /// 退避ジャーナル（パス, 開始フレーム, 書けたフレーム数）。
    part: Option<(PathBuf, u64, u64)>,
    /// 退避先にも書けなかった最後の音声（退避の続き）。
    after: Vec<f32>,
}

impl<S: Storage> Clone for UnsavedTail<S> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<S: Storage> UnsavedTail<S> {
    fn new(main: JournalWriter<S>, part: Option<(PathBuf, u64, u64)>, after: Vec<f32>) -> Self {
        Self(Arc::new(Mutex::new(Some(TailState { main, part, after }))))
    }

    /// まだ録音ファイルに入っていないフレーム数（書き終えたら 0）。
    pub fn frames(&self) -> u64 {
        self.0.lock().map_or(0, |state| {
            state.as_ref().map_or(0, |t| {
                let channels = u64::from(t.main.format().channels.max(1));
                t.main.pending_frames()
                    + t.part.as_ref().map_or(0, |p| p.2)
                    + t.after.len() as u64 / channels
            })
        })
    }

    /// 退避先へ書いた続き（あれば）。
    pub fn emergency_part(&self) -> Option<PathBuf> {
        self.0
            .lock()
            .ok()?
            .as_ref()?
            .part
            .as_ref()
            .map(|p| p.0.clone())
    }

    /// 録音ファイルへ書き足して閉じる。書けたら `Some(録音のフレーム数)`、
    /// もう書き終えていれば `None`。失敗したら末尾はそのまま持ち続ける。
    pub fn retry(&self) -> Result<Option<u64>, AudioError> {
        let mut slot = self
            .0
            .lock()
            .map_err(|_| AudioError::Device(tr!("audioRecorder.retry").into()))?;
        let Some(mut state) = slot.take() else {
            return Ok(None);
        };
        if let Some((path, start, _)) = &state.part {
            if let Err(e) = merge_part(&mut state.main, path, *start) {
                *slot = Some(state);
                return Err(e);
            }
            // 統合した中身を読み直して照合できたときだけ退避を消す（CODE-05）。照合できない・
            // 消せないときは退避を残す（次回の起動で、照合してから重複なく統合する）。
            let verified = state.main.path().is_some_and(|main| {
                crate::journal::part_is_merged(main, path, *start).unwrap_or(false)
            });
            if verified {
                let _ = std::fs::remove_file(path);
            }
            state.part = None;
        }
        let after = std::mem::take(&mut state.after);
        state.main.append(&after);
        match state.main.finish() {
            Ok(summary) => Ok(Some(summary.frames)),
            Err(failed) => {
                let (error, main) = *failed;
                state.main = main;
                *slot = Some(state);
                Err(error)
            }
        }
    }
}

impl UnsavedTail<File> {
    /// If the recording destination still cannot be written at shutdown, persist the
    /// in-memory tail as an independently recoverable emergency part in the OS temp area.
    pub fn persist_emergency(&self, fallback_dir: &Path) -> Result<Option<PathBuf>, AudioError> {
        let slot = self
            .0
            .lock()
            .map_err(|_| AudioError::Device(tr!("audioRecorder.persistEmergency").into()))?;
        let Some(state) = slot.as_ref() else {
            return Ok(None);
        };
        let main_path = state
            .main
            .path()
            .ok_or_else(|| AudioError::Format(tr!("audioRecorder.persistEmergency2").into()))?;
        let (dir, start, samples) = if let Some((part_path, part_start, part_frames)) = &state.part
        {
            let dir = part_path.parent().map_or_else(
                || std::env::temp_dir().join("desktop-asr-emergency"),
                Path::to_path_buf,
            );
            (
                dir,
                part_start.saturating_add(*part_frames),
                state.after.as_slice(),
            )
        } else {
            (
                fallback_dir.to_path_buf(),
                state.main.persisted_frames(),
                state.main.pending_samples(),
            )
        };
        if samples.is_empty() {
            return Ok(None);
        }
        std::fs::create_dir_all(&dir)
            .map_err(|e| AudioError::io(tr!("audioRecorder.persistEmergency3"), &e))?;
        let path = emergency_part_path(&dir, main_path, start);
        let mut writer = if path.exists() {
            JournalWriter::open_append(&path)?
        } else {
            JournalWriter::create(&path, state.main.format(), 0)?
        };
        if writer.format() != state.main.format() {
            return Err(AudioError::Format(
                tr!("audioRecorder.persistEmergency4").into(),
            ));
        }
        let channels = usize::from(writer.format().channels);
        let skip = usize::try_from(writer.persisted_frames())
            .ok()
            .and_then(|frames| frames.checked_mul(channels))
            .ok_or_else(|| AudioError::Format(tr!("audioRecorder.persistEmergency5").into()))?;
        if skip > samples.len() {
            return Err(AudioError::Format(
                tr!("audioRecorder.persistEmergency6").into(),
            ));
        }
        // Emergency chunks must begin and end on interleaved frame boundaries.
        // JournalWriter::append intentionally ignores an incomplete trailing frame,
        // so reject malformed in-memory tails rather than silently losing samples.
        if channels == 0 || skip % channels != 0 || (samples.len() - skip) % channels != 0 {
            return Err(AudioError::Format(
                tr!("audioRecorder.persistEmergency7").into(),
            ));
        }
        // Persist in bounded frame-aligned chunks so the fallback does not duplicate
        // a multi-minute in-memory tail into a second equally large allocation.
        let chunk_frames = (EMERGENCY_CHUNK_SAMPLES / channels).max(1);
        let chunk_samples = chunk_frames
            .checked_mul(channels)
            .ok_or_else(|| AudioError::Format(tr!("audioRecorder.persistEmergency8").into()))?;
        for chunk in samples[skip..].chunks(chunk_samples) {
            writer.append(chunk);
            writer.persist()?;
        }
        match writer.finish() {
            Ok(_) => Ok(Some(path)),
            Err(failed) => Err(failed.0),
        }
    }
}

impl<S: Storage> std::fmt::Debug for UnsavedTail<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnsavedTail")
            .field("frames", &self.frames())
            .finish()
    }
}

impl<S: Storage> PartialEq for UnsavedTail<S> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// 録音スレッドが呼ぶ関数。
pub struct RecorderHandlers {
    pub on_event: Box<dyn FnMut(RecorderEvent) + Send>,
    /// ASR 用の 16 kHz（[`RecorderConfig::keep_channels`] なら元のチャンネル数のインターリーブ、
    /// そうでなければ mono）。詰まらないこと（永続化を遅らせないため）。
    pub on_pcm: Box<dyn FnMut(Vec<f32>) + Send>,
}

impl std::fmt::Debug for RecorderHandlers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecorderHandlers").finish_non_exhaustive()
    }
}

/// 実行中の録音。`stop` で止める（破棄しても止まる）。
#[derive(Debug)]
pub struct Recorder {
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    /// 一時停止中に音を検出したら自動で再開する（音源を失ったとき）。
    resume_armed: Arc<AtomicBool>,
    slot: SourceSlot,
    worker: Option<JoinHandle<()>>,
    format: JournalFormat,
    device: Option<String>,
}

impl Recorder {
    /// ジャーナルを作って録音を始める。ジャーナルを作れなければ始めない。
    pub fn start(
        source: Box<dyn Source>,
        config: &RecorderConfig,
        handlers: RecorderHandlers,
    ) -> Result<Self, AudioError> {
        let format = JournalFormat {
            sample_rate: source.sample_rate(),
            channels: source.channels(),
        };
        let resampler = Converter::new(format.sample_rate, format.channels, config.keep_channels)?;
        let journal = JournalWriter::create(&config.journal_path, format, config.created_ms)?;
        let device = source.device_name();
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let resume_armed = Arc::new(AtomicBool::new(false));
        let slot = SourceSlot::default();
        let max_unsaved_frames =
            u64::try_from(config.max_unsaved.as_millis() * u128::from(format.sample_rate) / 1000)
                .unwrap_or(u64::MAX);
        let max_unsaved_bytes = config.max_unsaved_bytes.max(4);
        let worker = Worker {
            dropped_seen: source.dropped_frames(),
            source,
            max_unsaved_frames,
            max_unsaved_bytes,
            gaps: Vec::new(),
            emergency_dir: config.emergency_dir.clone(),
            spill_frames: u64::try_from(
                config.spill_after.as_millis() * u128::from(format.sample_rate) / 1000,
            )
            .unwrap_or(u64::MAX),
            emergency: None,
            journal,
            resampler,
            handlers,
            stop: Arc::clone(&stop),
            paused: Arc::clone(&paused),
            resume_armed: Arc::clone(&resume_armed),
            slot: slot.clone(),
            survive_source_loss: config.survive_source_loss,
            preroll: std::collections::VecDeque::new(),
            loud_frames: 0,
            interval: config.persist_interval,
            path: config.journal_path.clone(),
            failed: false,
        };
        let worker = thread::Builder::new()
            .name("recorder".into())
            .spawn(move || worker.run())
            .map_err(|e| AudioError::Device(tr!("audioRecorder.start", e = e)))?;
        Ok(Self {
            stop,
            paused,
            resume_armed,
            slot,
            worker: Some(worker),
            format,
            device,
        })
    }

    pub fn format(&self) -> JournalFormat {
        self.format
    }

    pub fn device(&self) -> Option<&str> {
        self.device.as_deref()
    }

    /// 録音を止め、残りの音声を永続化し終えるまで待つ（`Stopped` はその前に届く）。
    pub fn stop(mut self) {
        self.halt();
    }

    /// 一時停止する・再開する。一時停止中はデバイスを開いたまま入力を読み捨てる（ジャーナルにも
    /// 認識にも渡さず、時間軸も進めない）。再開すると、止めた位置の直後に続けて書く。
    /// 利用者の操作なので、音源を失ったときの自動の再開はやめる。
    pub fn set_paused(&self, paused: bool) {
        self.resume_armed.store(false, Ordering::Release);
        self.paused.store(paused, Ordering::Release);
    }

    /// 新しい音源を渡す口（`survive_source_loss` で音源を失ったとき）。
    pub fn source_slot(&self) -> SourceSlot {
        self.slot.clone()
    }

    /// 止める合図だけを送る（待たない）。
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    /// 停止を要求し、worker handleを切り離す。呼び出し側が終了期限を守る必要がある場合に使う。
    /// 録音workerはjournalへの書き込みを完了できる場合に限り終了する。完了前にプロセスが
    /// 終了した場合に備え、呼び出し側はrecovery markerを保持しなければならない。
    pub fn request_stop_and_detach(mut self) {
        self.stop.store(true, Ordering::Release);
        drop(self.worker.take());
    }

    fn halt(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.halt();
    }
}

struct Worker {
    source: Box<dyn Source>,
    journal: JournalWriter,
    resampler: Converter,
    handlers: RecorderHandlers,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    resume_armed: Arc<AtomicBool>,
    slot: SourceSlot,
    survive_source_loss: bool,
    /// 自動で再開する前の直前の音（インターリーブ、最大 `RESUME_PREROLL`）。
    preroll: std::collections::VecDeque<f32>,
    /// 続けて大きかったフレーム数（自動で再開する判定）。
    loud_frames: u64,
    interval: Duration,
    path: PathBuf,
    failed: bool,
    max_unsaved_frames: u64,
    max_unsaved_bytes: usize,
    dropped_seen: u64,
    gaps: Vec<(u64, u64)>,
    emergency_dir: Option<PathBuf>,
    spill_frames: u64,
    /// 退避中のジャーナル（書き手, 開始フレーム, パス）。退避したら録音の終わりまでこちらへ書く。
    emergency: Option<(JournalWriter, u64, PathBuf)>,
}

impl Worker {
    fn active(&mut self) -> &mut JournalWriter {
        match &mut self.emergency {
            Some((writer, ..)) => writer,
            None => &mut self.journal,
        }
    }

    /// 取得したフレーム数（録音の先頭から）。
    fn captured(&self) -> u64 {
        self.emergency.as_ref().map_or_else(
            || self.journal.captured_frames(),
            |(w, start, _)| start + w.captured_frames(),
        )
    }

    /// どこかのディスクへ永続化できたフレーム数（録音先＋退避先）。
    fn persisted(&self) -> u64 {
        self.emergency.as_ref().map_or_else(
            || self.journal.persisted_frames(),
            |(w, start, _)| start + w.persisted_frames(),
        )
    }

    /// 録音先に書けない状態が続いたら、続きを退避先へ書く。
    fn spill(&mut self) {
        let Some(dir) = &self.emergency_dir else {
            return;
        };
        let start = self.journal.persisted_frames();
        let path = emergency_part_path(dir, &self.path, start);
        let created = std::fs::create_dir_all(dir)
            .map_err(|e| AudioError::io(tr!("audioRecorder.spill"), &e))
            .and_then(|()| JournalWriter::create(&path, self.journal.format(), 0));
        let Ok(mut writer) = created else {
            return;
        };
        let pending = self.journal.take_pending();
        writer.append(&pending);
        self.emergency = Some((writer, start, path.clone()));
        self.emit_event(RecorderEvent::Spilled { path, at: start });
    }

    fn run(mut self) {
        // Keep the Worker owned after a source/worker panic so finish() can persist
        // everything already copied into the journal's pending buffer and emit Stopped.
        if catch_unwind(AssertUnwindSafe(|| self.run_loop())).is_err() {
            let _ = catch_unwind(AssertUnwindSafe(|| self.source.stop()));
            self.emit_event(RecorderEvent::SourceFailed(tr!("audioRecorder.run").into()));
        }
        self.finish();
    }

    fn run_loop(&mut self) {
        const WAIT: Duration = Duration::from_millis(20);
        let mut buffer = Vec::new();
        let mut last_persist = Instant::now();
        let mut stopping = false;
        loop {
            if !stopping && self.stop.load(Ordering::Acquire) {
                stopping = true;
                self.source.stop();
            }
            buffer.clear();
            let read_result = self.read_source(&mut buffer, WAIT);
            let Ok(read) = read_result else {
                // Some Source implementations may append samples before panicking.
                // Preserve that partial output before terminating the input loop.
                self.take(&buffer);
                self.emit_event(RecorderEvent::SourceFailed(
                    tr!("audioRecorder.wait").into(),
                ));
                break;
            };
            if self.paused.load(Ordering::Acquire) {
                // 一時停止中の入力と、その間に音源が捨てた分は録音に入れない（欠落でもない）。
                self.dropped_seen = self.source.dropped_frames();
                if !stopping {
                    self.watch_for_sound(&buffer);
                }
            } else {
                self.take(&buffer);
                self.fill_dropped();
            }
            while let Some(notice) = self.source.take_notice() {
                self.emit_event(RecorderEvent::SourceNotice(notice));
            }
            match read {
                SourceRead::Ok if !(stopping && buffer.is_empty()) => {}
                SourceRead::Ok | SourceRead::Ended => break,
                SourceRead::Failed(message) if self.survive_source_loss && !stopping => {
                    self.lose_source(message);
                }
                SourceRead::Failed(message) => {
                    self.emit_event(RecorderEvent::SourceFailed(message));
                    break;
                }
            }
            if !stopping {
                self.install_offered_source();
            }
            if last_persist.elapsed() >= self.interval {
                last_persist = Instant::now();
                self.persist();
                let unsaved = self.active().pending_frames();
                let retained_bytes = self.active().pending_bytes();
                if !stopping
                    && self.failed
                    && (unsaved > self.max_unsaved_frames
                        || retained_bytes > self.max_unsaved_bytes)
                {
                    self.emit_event(RecorderEvent::UnsavedLimit { frames: unsaved });
                    stopping = true;
                    self.source.stop();
                }
            }
        }
    }

    /// 音源を失った: 一時停止し、新しい音源が来て音を検出したら自動で再開する。
    fn lose_source(&mut self, message: String) {
        let _ = catch_unwind(AssertUnwindSafe(|| self.source.stop()));
        let format = self.journal.format();
        self.source = Box::new(NoInput {
            rate: format.sample_rate,
            channels: format.channels,
            ended: false,
        });
        self.dropped_seen = 0;
        self.paused.store(true, Ordering::Release);
        self.resume_armed.store(true, Ordering::Release);
        self.preroll.clear();
        self.loud_frames = 0;
        self.emit_event(RecorderEvent::SourceLost(message));
    }

    /// 渡された新しい音源があれば、録音ファイルの形式に合わせて使い始める。
    fn install_offered_source(&mut self) {
        let Some(offered) = self.slot.take() else {
            return;
        };
        let format = self.journal.format();
        let device = offered.device_name();
        match crate::source_adapters::Conform::wrap(offered, format.sample_rate, format.channels) {
            Ok(source) => {
                let _ = catch_unwind(AssertUnwindSafe(|| self.source.stop()));
                self.source = source;
                self.dropped_seen = self.source.dropped_frames();
                self.preroll.clear();
                self.loud_frames = 0;
                self.emit_event(RecorderEvent::SourceRestored { device });
            }
            Err(e) => eprintln!("audio: 新しい音源を録音の形式に合わせられません: {e}"),
        }
    }

    /// 一時停止中（自動で再開するとき）: 音が続いたら、直前の音も含めて書いて再開する。
    fn watch_for_sound(&mut self, samples: &[f32]) {
        if samples.is_empty() || !self.resume_armed.load(Ordering::Acquire) {
            return;
        }
        let format = self.journal.format();
        let channels = usize::from(format.channels.max(1));
        let keep = usize::try_from(duration_frames(RESUME_PREROLL, format.sample_rate))
            .unwrap_or(usize::MAX / 4)
            * channels;
        self.preroll.extend(samples.iter().copied());
        let excess = self.preroll.len().saturating_sub(keep);
        self.preroll.drain(..excess);
        #[allow(clippy::cast_precision_loss)] // 音の大きさの目安
        let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
        let frames = (samples.len() / channels) as u64;
        self.loud_frames = if rms >= RESUME_RMS {
            self.loud_frames + frames
        } else {
            0
        };
        if self.loud_frames < duration_frames(RESUME_AFTER, format.sample_rate) {
            return;
        }
        // 利用者が同時に操作していたら、そちらを優先する（再開の合図が残っているときだけ）。
        if self
            .resume_armed
            .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        self.paused.store(false, Ordering::Release);
        let preroll: Vec<f32> = self.preroll.drain(..).collect();
        self.loud_frames = 0;
        self.take(&preroll);
        self.emit_event(RecorderEvent::AutoResumed);
    }

    fn read_source(
        &mut self,
        buffer: &mut Vec<f32>,
        wait: Duration,
    ) -> std::thread::Result<SourceRead> {
        catch_unwind(AssertUnwindSafe(|| self.source.read(buffer, wait)))
    }
    fn emit_event(&mut self, event: RecorderEvent) {
        if catch_unwind(AssertUnwindSafe(|| (self.handlers.on_event)(event))).is_err() {
            eprintln!("audio: 録音イベントの受け取り先が異常終了しました");
        }
    }

    fn emit_pcm(&mut self, pcm: Vec<f32>) {
        if catch_unwind(AssertUnwindSafe(|| (self.handlers.on_pcm)(pcm))).is_err() {
            eprintln!("audio: 録音PCMの受け取り先が異常終了しました");
        }
    }

    fn take(&mut self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        self.active().append(samples);
        let mut pcm = Vec::new();
        if let Err(e) = self.resampler.process(samples, &mut pcm) {
            // 形式は開始時に検査済みなので起きない想定。録音は続ける。
            eprintln!("audio: リサンプルに失敗: {e}");
        }
        if !pcm.is_empty() {
            self.emit_pcm(pcm);
        }
    }

    /// 音源が捨てたフレームを無音で埋める（以後の音声の位置をずらさない）。
    fn fill_dropped(&mut self) {
        let dropped = self.source.dropped_frames();
        let frames = dropped.saturating_sub(self.dropped_seen);
        if frames == 0 {
            return;
        }
        self.dropped_seen = dropped;
        let at = self.captured();
        // Keep the timeline correct in the journal and in the in-memory result even when
        // the sidecar cannot be synced. The silence is the durable representation of the
        // missing interval; the sidecar additionally preserves its semantic annotation.
        let gap_result = append_gap(&self.path, at, frames);
        if let Some(last) = self.gaps.last_mut()
            && last.0.saturating_add(last.1) == at
        {
            last.1 = last.1.saturating_add(frames);
        } else {
            self.gaps.push((at, frames));
        }
        // Bound transient allocation independently of the device's reported loss count.
        let channels = usize::from(self.journal.format().channels);
        let silence = vec![0.0; SILENCE_CHUNK_FRAMES * channels];
        let chunk_frames = u64::try_from(SILENCE_CHUNK_FRAMES).expect("constant fits u64");
        let mut remaining = frames;
        while remaining > 0 {
            let count = usize::try_from(remaining.min(chunk_frames))
                .expect("count is bounded by the silence chunk");
            self.take(&silence[..count * channels]);
            remaining -= u64::try_from(count).expect("count is bounded by u64");
        }
        if let Err(e) = gap_result {
            let message = tr!("audioRecorder.fillDropped", e = e);
            self.emit_event(RecorderEvent::SourceFailed(message));
            self.stop.store(true, Ordering::Release);
        }
        self.emit_event(RecorderEvent::InputOverrun { at, frames });
    }

    fn persist(&mut self) {
        let result = self.active().persist();
        // 録音先に書けない状態が続いたら、続きを退避先へ書く（メモリに溜め続けない）。
        if result.is_err()
            && self.emergency.is_none()
            && self.journal.pending_frames() >= self.spill_frames
        {
            self.spill();
        }
        let result = if self.emergency.is_some() && result.is_err() {
            self.active().persist()
        } else {
            result
        };
        match result {
            Ok(_) => {
                if std::mem::take(&mut self.failed) {
                    self.emit_event(RecorderEvent::PersistRecovered);
                }
            }
            Err(error) => {
                if !self.failed {
                    self.failed = true;
                    let failure = self
                        .active()
                        .failure()
                        .cloned()
                        .unwrap_or(IoFailure::Other(String::new()));
                    self.emit_event(RecorderEvent::PersistFailed {
                        failure,
                        message: error.to_string(),
                    });
                }
            }
        }
        let (captured, persisted) = (self.captured(), self.persisted());
        self.emit_event(RecorderEvent::Progress {
            captured,
            persisted,
        });
    }

    fn finish(mut self) {
        let mut pcm = Vec::new();
        if self.resampler.finish(&mut pcm).is_ok() && !pcm.is_empty() {
            self.emit_pcm(pcm);
        }
        self.persist();
        let format = self.journal.format();
        let (captured, persisted) = (self.captured(), self.persisted());
        // Take the completion callback only after persist() has delivered its final
        // Progress/PersistFailed notifications. JournalWriter::finish owns the writer,
        // so the callback must not borrow Worker when Stopped is emitted below.
        let mut on_event = std::mem::replace(&mut self.handlers.on_event, Box::new(|_| {}));
        let unsaved = if let Some((writer, start, path)) = self.emergency.take() {
            // 退避した録音: 録音ファイルへの統合は後で（書けるようになったら）行う。
            let (frames, after) = match writer.finish() {
                Ok(summary) => (summary.frames, Vec::new()),
                Err(failed) => {
                    let mut writer = failed.1;
                    (writer.persisted_frames(), writer.take_pending())
                }
            };
            Some(UnsavedTail::new(
                self.journal,
                Some((path, start, frames)),
                after,
            ))
        } else {
            match self.journal.finish() {
                Ok(_) => None,
                Err(failed) => Some(UnsavedTail::new(failed.1, None, Vec::new())),
            }
        };
        let stopped = RecorderEvent::Stopped(RecordedAudio {
            path: self.path,
            format,
            captured,
            persisted,
            unsaved,
            gaps: self.gaps,
        });
        if catch_unwind(AssertUnwindSafe(|| on_event(stopped))).is_err() {
            eprintln!("audio: 録音イベントの受け取り先が異常終了しました");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::mpsc;

    use super::*;
    use crate::journal::recover;

    /// 決まった音声を少しずつ返す音源。
    struct Script {
        rate: u32,
        channels: u16,
        data: Vec<f32>,
        step: usize,
        fail_at: Option<usize>,
        stopped: bool,
    }

    impl Source for Script {
        fn sample_rate(&self) -> u32 {
            self.rate
        }
        fn channels(&self) -> u16 {
            self.channels
        }
        fn read(&mut self, out: &mut Vec<f32>, _wait: Duration) -> SourceRead {
            if let Some(at) = self.fail_at
                && self.data.len() <= at
            {
                return SourceRead::Failed("デバイスが外れました".into());
            }
            if self.data.is_empty() {
                // マイクのように、止めるまで終わらない。
                if self.stopped {
                    return SourceRead::Ended;
                }
                thread::sleep(Duration::from_millis(1));
                return SourceRead::Ok;
            }
            let n = self.step.min(self.data.len());
            out.extend(self.data.drain(..n));
            SourceRead::Ok
        }
        fn stop(&mut self) {
            self.stopped = true;
        }
    }

    /// The source appends a final block and then panics while reading.
    struct PanickingRead {
        reads: usize,
    }

    impl Source for PanickingRead {
        fn sample_rate(&self) -> u32 {
            16_000
        }
        fn channels(&self) -> u16 {
            1
        }
        fn read(&mut self, out: &mut Vec<f32>, _wait: Duration) -> SourceRead {
            self.reads += 1;
            out.extend([if self.reads == 1 { 0.25 } else { 0.5 }; 8]);
            assert_ne!(self.reads, 2, "injected source panic after partial read");
            SourceRead::Ok
        }
        fn stop(&mut self) {}
    }

    /// 2 回目の読み取りの後、100 フレームを捨てたことにする音源。
    struct Dropping {
        inner: Script,
        reads: u64,
    }

    impl Source for Dropping {
        fn sample_rate(&self) -> u32 {
            self.inner.rate
        }
        fn channels(&self) -> u16 {
            self.inner.channels
        }
        fn read(&mut self, out: &mut Vec<f32>, wait: Duration) -> SourceRead {
            self.reads += 1;
            self.inner.read(out, wait)
        }
        fn stop(&mut self) {
            self.inner.stop();
        }
        fn dropped_frames(&self) -> u64 {
            if self.reads >= 2 { 100 } else { 0 }
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("audio-recorder-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        let _ = std::fs::remove_file(&path);
        // PID は再利用されうるので、前回の欠落記録（.gaps）も残さない。
        let _ = std::fs::remove_file(gaps_path(&path));
        path
    }

    type Collected = (mpsc::Receiver<RecorderEvent>, Arc<Mutex<Vec<f32>>>);

    fn handlers() -> (RecorderHandlers, Collected) {
        let (tx, rx) = mpsc::channel();
        let pcm = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&pcm);
        (
            RecorderHandlers {
                on_event: Box::new(move |e| {
                    let _ = tx.send(e);
                }),
                on_pcm: Box::new(move |p| sink.lock().unwrap().extend(p)),
            },
            (rx, pcm),
        )
    }

    fn wait_stopped(rx: &mpsc::Receiver<RecorderEvent>) -> (Vec<RecorderEvent>, RecordedAudio) {
        let mut seen = Vec::new();
        loop {
            match rx
                .recv_timeout(Duration::from_secs(5))
                .expect("Stopped が届かない")
            {
                RecorderEvent::Stopped(audio) => return (seen, audio),
                other => seen.push(other),
            }
        }
    }

    #[test]
    fn records_to_the_journal_and_feeds_16k_mono() {
        let path = temp("rec.jrn");
        let source = Script {
            rate: 48_000,
            channels: 2,
            data: vec![0.25; 48_000 * 2],
            step: 960,
            fail_at: None,
            stopped: false,
        };
        let (handlers, (rx, pcm)) = handlers();
        let mut config = RecorderConfig::new(&path);
        config.persist_interval = Duration::from_millis(1);
        let recorder = Recorder::start(Box::new(source), &config, handlers).unwrap();
        // 全量を読み終えるまで待ってから止める。
        loop {
            if let Ok(RecorderEvent::Progress {
                captured: 48_000, ..
            }) = rx.recv_timeout(Duration::from_secs(5))
            {
                break;
            }
        }
        recorder.stop();
        let (_, audio) = wait_stopped(&rx);
        assert_eq!((audio.captured, audio.persisted), (48_000, 48_000));
        assert!(audio.unsaved.is_none());
        assert_eq!(pcm.lock().unwrap().len(), 16_000);
        assert_eq!(recover(&path).unwrap().frames, 48_000);
    }

    /// 止めるまで 160 フレームずつ出し続ける音源。出したフレーム数を数える。
    struct Endless {
        produced: Arc<std::sync::atomic::AtomicU64>,
        stopped: bool,
    }

    impl Source for Endless {
        fn sample_rate(&self) -> u32 {
            16_000
        }
        fn channels(&self) -> u16 {
            1
        }
        fn read(&mut self, out: &mut Vec<f32>, _wait: Duration) -> SourceRead {
            if self.stopped {
                return SourceRead::Ended;
            }
            thread::sleep(Duration::from_millis(2));
            out.extend([0.25; 160]);
            self.produced.fetch_add(160, Ordering::Relaxed);
            SourceRead::Ok
        }
        fn stop(&mut self) {
            self.stopped = true;
        }
    }

    #[test]
    fn paused_input_is_dropped_and_recording_continues_after_resume() {
        let path = temp("paused.jrn");
        let produced = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let source = Endless {
            produced: Arc::clone(&produced),
            stopped: false,
        };
        let (handlers, (rx, pcm)) = handlers();
        let mut config = RecorderConfig::new(&path);
        config.persist_interval = Duration::from_millis(1);
        let recorder = Recorder::start(Box::new(source), &config, handlers).unwrap();
        let wait_captured = |at_least: u64| loop {
            if let Ok(RecorderEvent::Progress { captured, .. }) =
                rx.recv_timeout(Duration::from_secs(5))
                && captured >= at_least
            {
                return captured;
            }
        };
        wait_captured(1_600);
        recorder.set_paused(true);
        let produced_at_pause = produced.load(Ordering::Relaxed);
        thread::sleep(Duration::from_millis(150));
        let produced_during_pause = produced.load(Ordering::Relaxed) - produced_at_pause;
        assert!(produced_during_pause >= 1_600, "音源は一時停止中も読まれる");
        recorder.set_paused(false);
        let resumed_at = produced.load(Ordering::Relaxed);
        while produced.load(Ordering::Relaxed) < resumed_at + 1_600 {
            thread::sleep(Duration::from_millis(5));
        }
        recorder.stop();
        let (_, audio) = wait_stopped(&rx);
        let total = produced.load(Ordering::Relaxed);
        // 一時停止の間に出た分（読み取り 1 回分の行き違いを除く）は録音に入らない。
        assert!(audio.captured + produced_during_pause - 160 <= total);
        assert!(audio.captured >= 1_600 + 1_600 - 160, "再開後も書き続ける");
        assert!(audio.gaps.is_empty(), "一時停止は欠落ではない");
        assert_eq!(recover(&path).unwrap().frames, audio.captured);
        assert_eq!(pcm.lock().unwrap().len() as u64, audio.captured);
    }

    /// `quiet` 回は静か、その後は大きい音を 160 フレームずつ出す音源（`fail_after` 回で失敗もできる）。
    struct Levels {
        rate: u32,
        channels: u16,
        reads: usize,
        quiet: usize,
        fail_after: Option<usize>,
        stopped: bool,
    }

    impl Source for Levels {
        fn sample_rate(&self) -> u32 {
            self.rate
        }
        fn channels(&self) -> u16 {
            self.channels
        }
        fn device_name(&self) -> Option<String> {
            Some(format!("{} Hz", self.rate))
        }
        fn read(&mut self, out: &mut Vec<f32>, _wait: Duration) -> SourceRead {
            if self.stopped {
                return SourceRead::Ended;
            }
            self.reads += 1;
            if self.fail_after.is_some_and(|n| self.reads > n) {
                return SourceRead::Failed("デバイスが外れました".into());
            }
            thread::sleep(Duration::from_millis(2));
            let level = if self.reads <= self.quiet { 0.001 } else { 0.3 };
            out.extend(std::iter::repeat_n(level, 160 * usize::from(self.channels)));
            SourceRead::Ok
        }
        fn stop(&mut self) {
            self.stopped = true;
        }
    }

    #[test]
    fn lost_source_pauses_and_a_new_source_resumes_on_sound() {
        let path = temp("lost.jrn");
        let (handlers, (rx, _pcm)) = handlers();
        let mut config = RecorderConfig::new(&path);
        config.persist_interval = Duration::from_millis(1);
        config.survive_source_loss = true;
        let first = Levels {
            rate: 16_000,
            channels: 1,
            reads: 0,
            quiet: 0,
            fail_after: Some(20),
            stopped: false,
        };
        let recorder = Recorder::start(Box::new(first), &config, handlers).unwrap();
        let mut seen = Vec::new();
        let mut wait_event = |want: &dyn Fn(&RecorderEvent) -> bool| loop {
            let event = rx
                .recv_timeout(Duration::from_secs(5))
                .expect("知らせが届かない");
            let hit = want(&event);
            seen.push(event);
            if hit {
                return;
            }
        };
        wait_event(&|e| matches!(e, RecorderEvent::SourceLost(_)));
        // 別のレート・チャンネルのデバイスでも、録音ファイルの形式に合わせて続ける。
        recorder.source_slot().offer(Box::new(Levels {
            rate: 48_000,
            channels: 2,
            reads: 0,
            quiet: 30,
            fail_after: None,
            stopped: false,
        }));
        wait_event(
            &|e| matches!(e, RecorderEvent::SourceRestored { device } if device.as_deref() == Some("48000 Hz")),
        );
        wait_event(&|e| matches!(e, RecorderEvent::AutoResumed));
        thread::sleep(Duration::from_millis(50));
        recorder.stop();
        let (_, audio) = wait_stopped(&rx);
        assert!(
            !seen
                .iter()
                .any(|e| matches!(e, RecorderEvent::SourceFailed(_)))
        );
        assert_eq!(audio.format.sample_rate, 16_000);
        assert_eq!(audio.format.channels, 1);
        assert!(audio.gaps.is_empty(), "デバイスの切り替えは欠落ではない");
        // 失う前の 20 回分（3200 フレーム）に、再開後の音（直前の音を含む）が続く。
        assert!(audio.captured > 3_200, "再開後も書く: {}", audio.captured);
        assert_eq!(recover(&path).unwrap().frames, audio.captured);
    }

    #[test]
    fn manual_pause_after_a_lost_source_is_not_resumed_by_sound() {
        let path = temp("lost-manual.jrn");
        let (handlers, (rx, _pcm)) = handlers();
        let mut config = RecorderConfig::new(&path);
        config.persist_interval = Duration::from_millis(1);
        config.survive_source_loss = true;
        let first = Levels {
            rate: 16_000,
            channels: 1,
            reads: 0,
            quiet: 0,
            fail_after: Some(5),
            stopped: false,
        };
        let recorder = Recorder::start(Box::new(first), &config, handlers).unwrap();
        loop {
            if let Ok(RecorderEvent::SourceLost(_)) = rx.recv_timeout(Duration::from_secs(5)) {
                break;
            }
        }
        // 利用者が一時停止を選んだら、音がしても勝手に再開しない。
        recorder.set_paused(true);
        recorder.source_slot().offer(Box::new(Levels {
            rate: 16_000,
            channels: 1,
            reads: 0,
            quiet: 0,
            fail_after: None,
            stopped: false,
        }));
        thread::sleep(Duration::from_millis(200));
        recorder.stop();
        let (seen, audio) = wait_stopped(&rx);
        assert!(!seen.iter().any(|e| matches!(e, RecorderEvent::AutoResumed)));
        assert_eq!(audio.captured, 800);
    }

    #[test]
    fn source_worker_panic_persists_partial_read_and_emits_stopped() {
        let path = temp("source-panic.jrn");
        let (handlers, (rx, _pcm)) = handlers();
        let mut config = RecorderConfig::new(&path);
        config.persist_interval = Duration::from_secs(60);
        let recorder =
            Recorder::start(Box::new(PanickingRead { reads: 0 }), &config, handlers).unwrap();
        let (events, audio) = wait_stopped(&rx);
        recorder.stop();
        assert!(events.iter().any(|event| {
            matches!(event, RecorderEvent::SourceFailed(message) if message.contains("異常終了"))
        }));
        let mut final_progress_seen = false;
        for event in &events {
            if matches!(event, RecorderEvent::Progress { .. }) {
                final_progress_seen = true;
                break;
            }
        }
        assert!(
            final_progress_seen,
            "the final persistence notification must reach the caller"
        );
        assert_eq!((audio.captured, audio.persisted), (16, 16));
        assert!(audio.unsaved.is_none());
        assert_eq!(recover(&path).unwrap().frames, 16);
    }
    #[test]
    fn device_loss_keeps_what_was_captured() {
        let path = temp("lost.jrn");
        let source = Script {
            rate: 16_000,
            channels: 1,
            data: vec![0.1; 8_000],
            step: 1_000,
            fail_at: Some(3_000),
            stopped: false,
        };
        let (handlers, (rx, pcm)) = handlers();
        let recorder =
            Recorder::start(Box::new(source), &RecorderConfig::new(&path), handlers).unwrap();
        let (seen, audio) = wait_stopped(&rx);
        assert!(
            seen.iter()
                .any(|e| matches!(e, RecorderEvent::SourceFailed(_)))
        );
        assert_eq!((audio.captured, audio.persisted), (5_000, 5_000));
        assert_eq!(pcm.lock().unwrap().len(), 5_000);
        drop(recorder);
    }

    #[test]
    fn journal_that_cannot_be_created_refuses_to_start() {
        let path = temp("exists.jrn");
        std::fs::write(&path, b"x").unwrap();
        let source = Script {
            rate: 16_000,
            channels: 1,
            data: Vec::new(),
            step: 1,
            fail_at: None,
            stopped: false,
        };
        let (handlers, _) = handlers();
        assert!(Recorder::start(Box::new(source), &RecorderConfig::new(&path), handlers).is_err());
    }

    /// 共有フラグで書き込み失敗を切り替えられる記憶域。
    #[derive(Clone, Default)]
    struct Switchable {
        bytes: Arc<Mutex<Vec<u8>>>,
        full: Arc<AtomicBool>,
    }

    impl Storage for Switchable {
        fn write_at(&mut self, offset: u64, bytes: &[u8]) -> std::io::Result<()> {
            if self.full.load(Ordering::SeqCst) {
                return Err(std::io::Error::from(std::io::ErrorKind::StorageFull));
            }
            let mut b = self.bytes.lock().unwrap();
            b.truncate(usize::try_from(offset).unwrap());
            b.extend_from_slice(bytes);
            Ok(())
        }
        fn sync(&mut self) -> std::io::Result<()> {
            Ok(())
        }
        fn truncate(&mut self, len: u64) -> std::io::Result<()> {
            self.bytes
                .lock()
                .unwrap()
                .truncate(usize::try_from(len).unwrap());
            Ok(())
        }
    }

    #[test]
    fn unsaved_tail_can_be_persisted_as_an_emergency_part() {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("audio-tail-emergency-{id}"));
        std::fs::create_dir_all(&dir).unwrap();
        let main = dir.join(format!("recording-{id}.jrn"));
        let mut writer = JournalWriter::create(
            &main,
            JournalFormat {
                sample_rate: 16_000,
                channels: 1,
            },
            0,
        )
        .unwrap();
        writer.append(&[0.1, 0.2, 0.3, 0.4]);
        let tail = UnsavedTail::new(writer, None, Vec::new());

        let part = tail
            .persist_emergency(&std::env::temp_dir().join("desktop-asr-emergency"))
            .unwrap()
            .unwrap();
        let mut reader = crate::JournalReader::new(std::fs::File::open(&part).unwrap()).unwrap();
        let recovered = reader.next_block().unwrap().unwrap();
        assert_eq!(recovered, [0.1, 0.2, 0.3, 0.4]);
        drop(reader);
        drop(tail);
        std::fs::remove_file(part).unwrap();
        std::fs::remove_file(main).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn emergency_persist_preserves_multichannel_pcm_across_chunk_boundaries() {
        for channels in [3_u16, 5, 6, 8] {
            let id = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!("audio-tail-emergency-{id}-{channels}"));
            std::fs::create_dir_all(&dir).unwrap();
            let main = dir.join("recording.jrn");
            let format = JournalFormat {
                sample_rate: 16_000,
                channels,
            };
            let mut writer = JournalWriter::create(&main, format, 0).unwrap();
            let total_frames = (EMERGENCY_CHUNK_SAMPLES / usize::from(channels)) * 2 + 17;
            let total_samples = total_frames * usize::from(channels);
            let samples: Vec<f32> = (0..total_samples)
                .map(|index| f32::from(u16::try_from(index % 65_521).unwrap()) / 65_521.0)
                .collect();
            assert_eq!(samples.len() % usize::from(channels), 0);
            // Model the real unsaved-tail state: samples are pending in the main
            // journal after a failed persist, not in the separate post-spill buffer.
            writer.append(&samples);
            let tail = UnsavedTail::new(writer, None, Vec::new());

            let part = tail.persist_emergency(&dir).unwrap().unwrap();
            let mut reader =
                crate::JournalReader::new(std::fs::File::open(&part).unwrap()).unwrap();
            let mut recovered = Vec::new();
            while let Some(block) = reader.next_block().unwrap() {
                recovered.extend(block);
            }
            assert_eq!(recovered, samples, "{channels}ch emergency PCM changed");

            drop(reader);
            drop(tail);
            std::fs::remove_file(part).unwrap();
            std::fs::remove_file(main).unwrap();
            std::fs::remove_dir(dir).unwrap();
        }
    }

    /// 緊急退避先に一時的な障害があっても、失敗した試行で末尾を消費しない。
    /// 退避先が復旧した後の再試行で全サンプルを独立したジャーナルへ保存できる。
    #[test]
    fn failed_emergency_persist_keeps_tail_for_a_later_retry() {
        let main = temp("emergency-retry-main.jrn");
        let root = main.parent().unwrap().to_path_buf();
        let mut writer = JournalWriter::create(
            &main,
            JournalFormat {
                sample_rate: 16_000,
                channels: 1,
            },
            0,
        )
        .unwrap();
        writer.append(&[0.1, 0.2, 0.3, 0.4]);
        let tail = UnsavedTail::new(writer, None, Vec::new());

        let blocked = root.join("not-a-directory");
        std::fs::write(&blocked, b"block").unwrap();
        assert!(tail.persist_emergency(&blocked).is_err());
        assert_eq!(tail.frames(), 4, "failed persistence must keep all PCM");

        std::fs::remove_file(&blocked).unwrap();
        let fallback = root.join("recovered-emergency");
        let part = tail.persist_emergency(&fallback).unwrap().unwrap();
        let mut reader = crate::JournalReader::new(std::fs::File::open(&part).unwrap()).unwrap();
        assert_eq!(reader.next_block().unwrap().unwrap(), [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(
            tail.frames(),
            4,
            "writing an emergency copy does not mutate the source tail"
        );

        drop(reader);
        drop(tail);
        std::fs::remove_file(part).unwrap();
        std::fs::remove_file(main).unwrap();
        std::fs::remove_dir(fallback).unwrap();
    }

    #[test]
    fn unsaved_tail_is_kept_until_it_can_be_written() {
        let storage = Switchable::default();
        let format = JournalFormat {
            sample_rate: 16_000,
            channels: 1,
        };
        let mut writer = JournalWriter::with_storage(storage.clone(), format, 0).unwrap();
        writer.append(&[0.1; 100]);
        writer.persist().unwrap();
        storage.full.store(true, Ordering::SeqCst);
        writer.append(&[0.2; 50]);
        let (_, writer) = *writer.finish().unwrap_err();
        let tail = UnsavedTail::new(writer, None, Vec::new());
        assert_eq!(tail.frames(), 50);
        // 満杯のままなら失敗し、末尾は持ち続ける。
        assert!(tail.retry().is_err());
        assert_eq!(tail.frames(), 50);
        // 空きができれば書き足して閉じる。
        storage.full.store(false, Ordering::SeqCst);
        assert_eq!(tail.retry().unwrap(), Some(150));
        assert_eq!(tail.frames(), 0);
        assert_eq!(tail.retry().unwrap(), None);
        let bytes = storage.bytes.lock().unwrap().clone();
        let mut reader = crate::journal::JournalReader::new(&bytes[..]).unwrap();
        let mut all = Vec::new();
        while let Some(block) = reader.next_block().unwrap() {
            all.extend(block);
        }
        assert_eq!(all.len(), 150);
        assert!(all[100..].iter().all(|&v| (v - 0.2).abs() < 1e-6));
    }

    #[test]
    fn dropped_input_is_filled_with_silence_and_reported() {
        let path = temp("overrun.jrn");
        let source = Dropping {
            inner: Script {
                rate: 16_000,
                channels: 1,
                data: vec![0.5; 3_000],
                step: 1_000,
                fail_at: None,
                stopped: false,
            },
            reads: 0,
        };
        let (handlers, (rx, _pcm)) = handlers();
        let recorder =
            Recorder::start(Box::new(source), &RecorderConfig::new(&path), handlers).unwrap();
        loop {
            if let Ok(RecorderEvent::InputOverrun { at, frames }) =
                rx.recv_timeout(Duration::from_secs(5))
            {
                assert_eq!((at, frames), (2_000, 100));
                break;
            }
        }
        recorder.stop();
        let (_, audio) = wait_stopped(&rx);
        // 欠けた 100 フレームは無音で埋め、後ろの音声の位置を保つ。
        assert_eq!(audio.captured, 3_100);
        assert_eq!(audio.gaps, [(2_000, 100)]);
        assert_eq!(read_gaps(&path).unwrap(), [(2_000, 100)]);
        let mut reader =
            crate::journal::JournalReader::new(std::fs::File::open(&path).unwrap()).unwrap();
        let mut all = Vec::new();
        while let Some(block) = reader.next_block().unwrap() {
            all.extend(block);
        }
        assert!(all[2_000..2_100].iter().all(|&v| v == 0.0));
        assert!(all[2_100..].iter().all(|&v| (v - 0.5).abs() < 1e-6));
    }

    #[test]
    fn gap_sidecar_failure_keeps_silence_and_following_audio_in_timeline() {
        let path = temp("gap-sidecar-failure.jrn");
        let sidecar = gaps_path(&path);
        std::fs::create_dir_all(&sidecar).unwrap(); // append_gap must fail.
        let source = Dropping {
            inner: Script {
                rate: 16_000,
                channels: 1,
                data: vec![0.5; 3_000],
                step: 1_000,
                fail_at: None,
                stopped: false,
            },
            reads: 0,
        };
        let (handlers, (rx, _pcm)) = handlers();
        let recorder =
            Recorder::start(Box::new(source), &RecorderConfig::new(&path), handlers).unwrap();
        let (seen, audio) = wait_stopped(&rx);
        assert!(
            seen.iter()
                .any(|event| matches!(event, RecorderEvent::SourceFailed(_)))
        );
        assert_eq!(audio.captured, 3_100);
        assert_eq!(audio.gaps, [(2_000, 100)]);
        let samples = {
            let mut reader =
                crate::journal::JournalReader::new(std::fs::File::open(&path).unwrap()).unwrap();
            let mut all = Vec::new();
            while let Some(block) = reader.next_block().unwrap() {
                all.extend(block);
            }
            all
        };
        assert_eq!(samples.len(), 3_100);
        assert!(samples[2_000..2_100].iter().all(|&sample| sample == 0.0));
        assert!(
            samples[2_100..3_100]
                .iter()
                .all(|&sample| (sample - 0.5).abs() < 1e-6)
        );
        drop(recorder);
        let _ = std::fs::remove_dir_all(sidecar);
        let _ = std::fs::remove_file(path);
    }

    /// CODE-05: 書けるようになった後の統合では、録音ファイルを読み直して退避の全フレームを
    /// 照合できたときだけ退避を消す。
    #[test]
    fn retry_removes_the_part_only_after_rereading_the_journal() {
        let format = JournalFormat {
            sample_rate: 16_000,
            channels: 1,
        };
        let main_path = temp("verified-main.jrn");
        let part = temp("verified-part.jrn");
        let mut main = JournalWriter::create(&main_path, format, 0).unwrap();
        main.append(&[0.1; 100]);
        main.persist().unwrap();
        let mut writer = JournalWriter::create(&part, format, 0).unwrap();
        writer.append(&[0.2; 50]);
        writer.finish().unwrap();
        let tail = UnsavedTail::new(main, Some((part.clone(), 100, 50)), vec![0.3; 10]);
        assert_eq!(tail.retry().unwrap(), Some(160));
        assert!(!part.exists(), "照合できた退避は消す");
        assert_eq!(recover(&main_path).unwrap().frames, 160);
        let _ = std::fs::remove_file(main_path);
    }

    #[test]
    fn spilled_part_and_last_audio_are_merged_into_the_journal() {
        let storage = Switchable::default();
        let format = JournalFormat {
            sample_rate: 16_000,
            channels: 1,
        };
        let mut main = JournalWriter::with_storage(storage.clone(), format, 0).unwrap();
        main.append(&[0.1; 100]);
        main.persist().unwrap();
        // 録音先に書けない間の続き（100〜150）は退避先へ、最後の 10 は書けずにメモリ。
        let part = temp("spill-part.jrn");
        let mut writer = JournalWriter::create(&part, format, 0).unwrap();
        writer.append(&[0.2; 50]);
        writer.finish().unwrap();
        storage.full.store(true, Ordering::SeqCst);
        let tail = UnsavedTail::new(main, Some((part.clone(), 100, 50)), vec![0.3; 10]);
        assert_eq!(tail.frames(), 60);
        assert_eq!(tail.emergency_part().as_deref(), Some(part.as_path()));
        assert!(tail.retry().is_err());
        assert!(part.exists(), "統合できるまで退避は消さない");
        storage.full.store(false, Ordering::SeqCst);
        assert_eq!(tail.retry().unwrap(), Some(160));
        // 保存先のパスが無い（読み直して照合できない）ので、退避は消さずに残す。
        assert!(part.exists());
        let _ = std::fs::remove_file(&part);
        let bytes = storage.bytes.lock().unwrap().clone();
        let mut reader = crate::journal::JournalReader::new(&bytes[..]).unwrap();
        let mut all = Vec::new();
        while let Some(block) = reader.next_block().unwrap() {
            all.extend(block);
        }
        assert_eq!(all.len(), 160);
        assert!((all[120] - 0.2).abs() < 1e-6 && (all[155] - 0.3).abs() < 1e-6);
    }

    #[test]
    fn emergency_parts_are_found_by_name() {
        let dir = temp("parts-dir");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = emergency_part_path(&dir, Path::new("/x/recording-1.jrn"), 4800);
        std::fs::write(&path, b"").unwrap();
        std::fs::write(dir.join("other.jrn"), b"").unwrap();
        assert_eq!(
            emergency_parts(&dir),
            [(path, "recording-1".to_owned(), 4800)]
        );
    }
}

#[cfg(test)]
mod gaps_integrity_tests {
    use super::read_gaps;
    use std::io::ErrorKind;
    use std::path::PathBuf;

    fn fixture(name: &str, contents: Option<&[u8]>) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("audio-gaps-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let journal = root.join("recording.jrn");
        if let Some(contents) = contents {
            std::fs::write(super::gaps_path(&journal), contents).unwrap();
        }
        (root, journal)
    }

    #[test]
    fn missing_gap_sidecar_means_no_recorded_gaps() {
        let (root, journal) = fixture("missing", None);
        assert_eq!(read_gaps(&journal).unwrap(), []);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn parses_valid_ordered_gap_ranges() {
        let (root, journal) = fixture("valid", Some(b"0 12\n12 3\n40 2\n"));
        assert_eq!(read_gaps(&journal).unwrap(), [(0, 15), (40, 2)]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_malformed_zero_length_overlapping_and_overflow_ranges() {
        for (name, contents) in [
            ("malformed", &b"10 nope\n"[..]),
            ("extra", &b"10 2 trailing\n"[..]),
            ("zero", &b"10 0\n"[..]),
            ("overlap", &b"10 5\n14 2\n"[..]),
            ("overflow", &b"18446744073709551615 1\n"[..]),
            ("long", &[b'1'; 1_000][..]),
            ("blank", &b"\n10 2\n"[..]),
        ] {
            let (root, journal) = fixture(name, Some(contents));
            assert_eq!(
                read_gaps(&journal).unwrap_err().kind(),
                ErrorKind::InvalidData,
                "{name}"
            );
            let _ = std::fs::remove_dir_all(root);
        }
    }

    #[test]
    fn propagates_non_not_found_io_errors() {
        let (root, journal) = fixture("directory", None);
        std::fs::create_dir(super::gaps_path(&journal)).unwrap();
        assert!(read_gaps(&journal).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod gap_recovered_bounds_tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str, contents: &[u8]) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "audio-recorder-gap-bounds-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let journal = root.join("recording.jrn");
        std::fs::write(gaps_path(&journal), contents).unwrap();
        (root, journal)
    }

    #[test]
    fn accepts_gap_ranges_inside_recovered_prefix() {
        let (root, journal) = fixture("valid", b"10 5\n20 3\n");
        assert_eq!(
            read_gaps_within_frames(&journal, 23).unwrap(),
            vec![(10, 5), (20, 3)]
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_gap_start_at_or_beyond_recovered_end() {
        for (name, contents) in [
            ("at-end", &b"20 1\n"[..]),
            ("past-end", &b"21 1\n"[..]),
            ("cross-end", &b"19 2\n"[..]),
        ] {
            let (root, journal) = fixture(name, contents);
            assert_eq!(
                read_gaps_within_frames(&journal, 20).unwrap_err().kind(),
                std::io::ErrorKind::InvalidData,
                "{name}"
            );
            let _ = std::fs::remove_dir_all(root);
        }
    }

    #[test]
    fn allows_empty_gap_metadata_for_any_recovered_length() {
        let (root, journal) = fixture("empty", b"");
        assert_eq!(
            read_gaps_within_frames(&journal, 0).unwrap(),
            Vec::<(u64, u64)>::new()
        );
        let _ = std::fs::remove_dir_all(root);
    }
}

/// GPT-ROBUST-004A: 親フォルダの永続化は、できたときだけ `Synced` を返す。
#[cfg(test)]
mod gap_parent_sync_tests {
    use super::*;

    #[test]
    fn sync_of_an_existing_parent_reports_its_outcome() {
        let dir = std::env::temp_dir().join(format!("gap-parent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let result = sync_gap_parent(&dir.join("rec.gaps")).unwrap();
        // Unix は必ず Synced。Windows は環境次第で Unconfirmed もあり得る（成功とは偽らない）。
        if cfg!(unix) {
            assert_eq!(result, ParentSync::Synced);
        } else if let ParentSync::Unconfirmed(reason) = &result {
            assert_ne!(reason.as_str(), "");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_missing_parent_is_an_error_not_a_success() {
        let missing = std::env::temp_dir()
            .join("gap-parent-missing-xyz")
            .join("rec.gaps");
        assert!(sync_gap_parent(&missing).is_err());
    }
}
