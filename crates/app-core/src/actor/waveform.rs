//! 波形の表示用データの作成（別スレッド）と、アプリ管理領域へのキャッシュ（16.23.2・16.27）。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use audio::{AudioSource, PeakIndex, peaks_file_name};

use super::{Actor, Message};
use crate::waveform::WaveformJob;

/// キャッシュに残すファイルの数（古い順に消す）。
const MAX_CACHED: usize = 64;
/// キャッシュの総容量の上限（古いものから消す）。
const MAX_CACHE_BYTES: u64 = 256 * 1024 * 1024;

/// 作成スレッドから届く知らせ。
pub(super) enum WaveformReport {
    Progress(u64),
    Done(Result<PeakIndex, String>),
}

/// キャッシュの識別情報: .vdoc 内なら中身の SHA-256、取り込んだファイルなら場所・大きさ・更新時刻。
/// 録音ジャーナル（書き足される）はキャッシュしない。
fn cache_key(job: &WaveformJob) -> Option<String> {
    if let Some(identity) = &job.identity {
        return Some(identity.clone());
    }
    let source: &AudioSource = &job.source;
    if source.slice.is_some()
        || source
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("jrn"))
    {
        return None;
    }
    let meta = std::fs::metadata(&source.path).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(format!(
        "file:{}:{}:{modified}",
        source.path.display(),
        meta.len()
    ))
}

/// 最近使っていないキャッシュから消して、`MAX_CACHED` 件・`MAX_CACHE_BYTES` 以内にする。
fn prune_cache(dir: &Path) {
    prune_cache_to(dir, MAX_CACHED, MAX_CACHE_BYTES);
}

fn prune_cache_to(dir: &Path, max_files: usize, max_bytes: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "peaks"))
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            Some((meta.modified().ok()?, meta.len(), e.path()))
        })
        .collect();
    // 新しい順に、件数・容量の内に収まるものだけ残す。
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    let mut total = 0u64;
    for (i, (_, len, path)) in files.iter().enumerate() {
        total = total.saturating_add(*len);
        if i >= max_files || (i > 0 && total > max_bytes) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// 使ったキャッシュの更新時刻を今にする（最近使ったものを残すため）。
fn touch(path: &Path) {
    if let Ok(file) = std::fs::File::options().append(true).open(path) {
        let _ = file.set_modified(std::time::SystemTime::now());
    }
}

fn build(
    job: &WaveformJob,
    cache: Option<&Path>,
    cancel: &AtomicBool,
    sender: &std::sync::mpsc::Sender<Message>,
) -> Option<Result<PeakIndex, String>> {
    let key = cache_key(job);
    let cached = cache
        .zip(key.as_deref())
        .map(|(dir, key)| dir.join(peaks_file_name(key)));
    if let (Some(path), Some(key)) = (&cached, &key)
        && let Some(index) = PeakIndex::load(path, key, job.sample_rate, job.channels, job.frames)
    {
        touch(path);
        return Some(Ok(index));
    }
    let mut reader = match audio::open_source(&job.source) {
        Ok(reader) => reader,
        Err(e) => return Some(Err(e.to_string())),
    };
    let epoch = job.epoch;
    let step = (job.frames / 20).max(1);
    let mut next = step;
    let built = PeakIndex::build(reader.as_mut(), cancel, |done| {
        if done >= next {
            next = done + step;
            let _ = sender.send(Message::Waveform(epoch, WaveformReport::Progress(done)));
        }
    });
    match built {
        Ok(None) => None,
        Ok(Some(index)) => {
            if let (Some(path), Some(key)) = (&cached, &key) {
                if let Err(e) = index.save(path, key) {
                    eprintln!("desktop-asr: 波形のキャッシュを書けません: {e}");
                }
                if let Some(dir) = path.parent() {
                    prune_cache(dir);
                }
            }
            Some(Ok(index))
        }
        Err(e) => Some(Err(e.to_string())),
    }
}

impl Actor {
    /// 音声が替わっていれば、前の作成を取り消して新しく作り始める。状態が変われば知らせる。
    pub(super) fn maintain_waveform(&mut self) {
        let epoch_now = self.core.waveform_epoch();
        if self
            .waveform_cancel
            .as_ref()
            .is_some_and(|(epoch, _)| *epoch != epoch_now)
            && let Some((_, cancel)) = self.waveform_cancel.take()
        {
            // 音声が替わった・無くなった: 前の作成を止める（届いた結果も世代で捨てる）。
            cancel.store(true, Ordering::Release);
        }
        if let Some(job) = self.core.waveform_job() {
            let cancel = Arc::new(AtomicBool::new(false));
            self.waveform_cancel = Some((job.epoch, Arc::clone(&cancel)));
            let sender = self.sender.clone();
            let cache = self.maintenance.peaks_dir().map(Path::to_path_buf);
            let epoch = job.epoch;
            let spawned = thread::Builder::new()
                .name("waveform".into())
                .spawn(move || {
                    if let Some(result) = build(&job, cache.as_deref(), &cancel, &sender) {
                        let _ = sender.send(Message::Waveform(epoch, WaveformReport::Done(result)));
                    }
                });
            if let Err(e) = spawned {
                self.core
                    .waveform_finished(epoch, Err(format!("波形の作成を始められません: {e}")));
            }
        }
        if let Some(event) = self.core.take_waveform_change() {
            self.broadcast(&[event]);
        }
    }

    pub(super) fn waveform_report(&mut self, epoch: u64, report: WaveformReport) {
        match report {
            WaveformReport::Progress(done) => self.core.waveform_progress(epoch, done),
            WaveformReport::Done(result) => {
                if self
                    .waveform_cancel
                    .as_ref()
                    .is_some_and(|(e, _)| *e == epoch)
                {
                    self.waveform_cancel = None;
                }
                self.core.waveform_finished(epoch, result);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    #[test]
    fn prune_keeps_recent_files_within_count_and_size() {
        let dir = std::env::temp_dir().join(format!("peaks-prune-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let now = SystemTime::now();
        for (i, age) in [30u64, 20, 10, 0].iter().enumerate() {
            let path = dir.join(format!("{i}.peaks"));
            std::fs::write(&path, vec![0u8; 100]).unwrap();
            let file = std::fs::File::options().append(true).open(&path).unwrap();
            file.set_modified(now - Duration::from_secs(*age)).unwrap();
        }
        std::fs::write(dir.join("other.txt"), b"x").unwrap();
        // 容量 250 バイト: 新しい 2 件だけ残る。
        super::prune_cache_to(&dir, 10, 250);
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["2.peaks", "3.peaks", "other.txt"]);
        // 件数 1: 最新だけ残る。
        super::prune_cache_to(&dir, 1, u64::MAX);
        assert!(!dir.join("2.peaks").exists());
        assert!(dir.join("3.peaks").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
