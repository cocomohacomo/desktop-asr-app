//! 開いた .vdoc の音声の手元の写し（基本仕様 16.18.7・16.19.9, AT-018, ADR-0003 §8）。
//!
//! .vdoc が共有フォルダにあると、接続が切れたときに音声を読めなくなり、手元の別の場所へも
//! 保存できなくなる。開いたとき・保存した後に、音声をアプリ管理領域へ写し、以後はそこから読む。
//!
//! - 名前は内容の SHA-256（`<sha256>.<拡張子>`）。同じ音声は 1 つだけ持つ。写すときに数えた
//!   SHA-256 が .vdoc の記録と合わなければ使わない（壊れた写しを使わない）。
//! - 書きかけは一時名で書いてから名前を変える（途中で落ちても壊れた写しを残さない）。
//! - 使うたびに更新日時を進め、[`KEEP_DAYS`] 日使っていない写しは消す（今使うものは消さない）。

use fs4::FileExt;
use messages::tr;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, SystemTime};

use audio::AudioSource;
use sha2::{Digest, Sha256};

/// 使っていない写しを残す日数。
pub const KEEP_DAYS: u64 = 14;
/// Hard ceiling for cached audio; source files remain usable when the cache is full.
pub const MAX_CACHE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

const CACHE_LOCK_FILE_SUFFIX: &str = ".audio-cache.lock";

/// In-process gates complement the OS lock: some platforms scope advisory file
/// locks to a process, while separate `AudioCache` instances still need to serialize.
type CacheGate = Arc<Mutex<()>>;
type CacheGateRegistry = Mutex<HashMap<PathBuf, Weak<Mutex<()>>>>;

static CACHE_GATES: OnceLock<CacheGateRegistry> = OnceLock::new();

fn shared_gate(dir: &Path) -> CacheGate {
    let key = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let gates = CACHE_GATES.get_or_init(|| Mutex::new(HashMap::new()));
    let mut gates = gates
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    gates.retain(|_, gate| gate.strong_count() > 0);
    if let Some(gate) = gates.get(&key).and_then(Weak::upgrade) {
        return gate;
    }
    let gate = Arc::new(Mutex::new(()));
    gates.insert(key, Arc::downgrade(&gate));
    gate
}

#[derive(Debug, Clone)]
pub struct AudioCache {
    dir: PathBuf,
    /// Shared by all instances that resolve to the same cache directory in this process.
    gate: CacheGate,
}

impl AudioCache {
    pub fn open(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir)
            .map_err(|e| tr!("appAudioCache.open", dir = dir.display(), e = e))?;
        Ok(Self {
            dir: dir.to_path_buf(),
            gate: shared_gate(dir),
        })
    }

    /// .vdoc の中の音声（`source`、記録の SHA-256 は `sha256`）の写しを用意し、その読み出し元を返す。
    pub fn ensure(
        &self,
        source: &AudioSource,
        sha256: &str,
        extension: &str,
    ) -> Result<AudioSource, String> {
        self.ensure_after_reading(source, sha256, extension, None)
    }

    /// [`Self::ensure`] と同じ。`just_read` は、いま全体を読んで SHA-256 が `sha256` だった音声。
    /// それがこの写しそのものなら、同じ中身をもう一度は読まない（保存は写しを読んで書く）。
    pub fn ensure_after_reading(
        &self,
        source: &AudioSource,
        sha256: &str,
        extension: &str,
        just_read: Option<&AudioSource>,
    ) -> Result<AudioSource, String> {
        vdoc::progress::stage(vdoc::progress::ProgressStage::Caching);
        let _process_guard = self
            .gate
            .lock()
            .map_err(|_| tr!("appAudioCache.ensureAfterReading").to_owned())?;
        let _file_guard = self.lock_across_processes()?;
        // 順番を待つ間に要らなくなっていれば、調べ始めない。
        if vdoc::progress::cancelled() {
            return Err(tr!("appAudioCache.ensureAfterReading2").to_owned());
        }
        let name = format!(
            "{}.{}",
            sha256.to_ascii_lowercase(),
            extension.to_ascii_lowercase()
        );
        if name.contains(['/', '\\']) || sha256.len() != 64 {
            return Err(tr!("appAudioCache.ensureAfterReading3").into());
        }
        let target = self.dir.join(&name);
        let expected_len = match source.slice {
            Some(slice) => slice.len,
            None => File::open(&source.path)
                .and_then(|file| file.metadata())
                .map_err(|e| tr!("appAudioCache.ensureAfterReading4", e = e))?
                .len(),
        };
        let same_size =
            std::fs::metadata(&target).is_ok_and(|m| m.is_file() && m.len() == expected_len);
        let already_read =
            same_size && just_read.is_some_and(|read| read.slice.is_none() && read.path == target);
        if already_read {
            // 呼び出し側が見積もった、読み直す分は要らない。
            vdoc::progress::release(expected_len);
        }
        let reusable = already_read || (same_size && hash_matches(&target, sha256)?);
        if !reusable {
            // A same-sized but corrupted cache entry must never be treated as valid.
            let _ = std::fs::remove_file(&target);
            self.prune(&target);
            let current = cache_bytes(&self.dir)?;
            if expected_len > MAX_CACHE_BYTES
                || current
                    .checked_add(expected_len)
                    .is_none_or(|n| n > MAX_CACHE_BYTES)
            {
                return Err(tr!(
                    "appAudioCache.ensureAfterReading5",
                    max_cache_bytes = MAX_CACHE_BYTES
                ));
            }
            self.copy(source, sha256, &target)?;
        }
        touch(&target);
        self.prune(&target);
        Ok(AudioSource {
            path: target,
            slice: None,
            extension: Some(extension.to_owned()),
        })
    }

    /// この置き場の写しなら消す（音声の前後を切り取って保存した後の、切り取る前の音声）。
    pub fn forget(&self, source: &AudioSource) {
        if source.slice.is_some() || source.path.parent() != Some(&self.dir) {
            return;
        }
        let Ok(_process_guard) = self.gate.lock() else {
            return;
        };
        if let Ok(_file_guard) = self.lock_across_processes() {
            // 消せなければ、使わなくなった写しとして後で片付く。
            let _ = std::fs::remove_file(&source.path);
        }
    }

    /// Hold a stable lock-file inode while checking quota, pruning, and copying.
    /// The file is never removed by prune, so all cooperating processes lock the
    /// same inode for the same canonical cache directory.
    fn lock_file_path(&self) -> Result<PathBuf, String> {
        let cache_dir = std::fs::canonicalize(&self.dir)
            .map_err(|error| tr!("appAudioCache.lockFilePath", error = error))?;
        let parent = cache_dir.parent().unwrap_or(&cache_dir);
        let directory_name = cache_dir
            .file_name()
            .unwrap_or(std::ffi::OsStr::new("cache"))
            .to_string_lossy();
        Ok(parent.join(format!(".{directory_name}{CACHE_LOCK_FILE_SUFFIX}")))
    }

    fn lock_across_processes(&self) -> Result<File, String> {
        // Keep the coordination file beside, not inside, the payload directory.
        // Existing callers enumerate the audio directory as audio files only.
        let path = self.lock_file_path()?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|error| tr!("appAudioCache.lockAcrossProcesses", error = error))?;
        FileExt::lock(&file)
            .map_err(|error| tr!("appAudioCache.lockAcrossProcesses2", error = error))?;
        Ok(file)
    }

    fn copy(&self, source: &AudioSource, sha256: &str, target: &Path) -> Result<(), String> {
        let fail = |e: std::io::Error| tr!("appAudioCache.copy", e = e);
        let mut input = File::open(&source.path).map_err(fail)?;
        let mut remaining = match source.slice {
            Some(slice) => {
                input.seek(SeekFrom::Start(slice.offset)).map_err(fail)?;
                slice.len
            }
            None => input.metadata().map_err(fail)?.len(),
        };
        let temp = self
            .dir
            .join(format!(".{:016x}.part", rand::random::<u64>()));
        let result = (|| {
            let mut output = File::create(&temp).map_err(fail)?;
            let mut hasher = Sha256::new();
            let mut buffer = vec![0u8; 1 << 20];
            while remaining > 0 {
                let want =
                    usize::try_from(remaining.min(buffer.len() as u64)).unwrap_or(buffer.len());
                let n = input.read(&mut buffer[..want]).map_err(fail)?;
                if n == 0 {
                    return Err(tr!("appAudioCache.copy2").to_owned());
                }
                hasher.update(&buffer[..n]);
                vdoc::progress::advance(n as u64);
                if vdoc::progress::cancelled() {
                    return Err(tr!("appAudioCache.ensureAfterReading2").to_owned());
                }
                output.write_all(&buffer[..n]).map_err(fail)?;
                remaining -= n as u64;
            }
            output.sync_all().map_err(fail)?;
            let actual = hex(&hasher.finalize());
            if !actual.eq_ignore_ascii_case(sha256) {
                return Err(tr!("appAudioCache.copy3").to_owned());
            }
            std::fs::rename(&temp, target).map_err(fail)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        result
    }

    /// 長く使っていない写しと、書きかけを消す（`keep` は消さない）。
    fn prune(&self, keep: &Path) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let limit = Duration::from_secs(KEEP_DAYS * 24 * 60 * 60);
        let now = SystemTime::now();
        for entry in entries.flatten() {
            let path = entry.path();
            if path == keep {
                continue;
            }
            let old = entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age > limit));
            // 書きかけは 1 日たてば消す（別のアプリの実行が書いている途中のものは消さない）。
            let stale_part = path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with(".part"))
                && entry.metadata().and_then(|m| m.modified()).is_ok_and(|t| {
                    now.duration_since(t)
                        .is_ok_and(|age| age > Duration::from_secs(86_400))
                });
            if old || stale_part {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

fn cache_bytes(dir: &Path) -> Result<u64, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| tr!("appAudioCache.cacheBytes", e = e))?;
    let mut total = 0u64;
    for entry in entries {
        let entry = entry.map_err(|e| tr!("appAudioCache.cacheBytes", e = e))?;
        let metadata = entry
            .metadata()
            .map_err(|e| tr!("appAudioCache.cacheBytes", e = e))?;
        if metadata.is_file() {
            total = total
                .checked_add(metadata.len())
                .ok_or_else(|| tr!("appAudioCache.cacheBytes2").to_owned())?;
        }
    }
    Ok(total)
}

fn hash_matches(path: &Path, expected: &str) -> Result<bool, String> {
    let mut file = File::open(path).map_err(|e| tr!("appAudioCache.hashMatches", e = e))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let n = file
            .read(&mut buffer)
            .map_err(|e| tr!("appAudioCache.hashMatches", e = e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        vdoc::progress::advance(n as u64);
        if vdoc::progress::cancelled() {
            return Err(tr!("appAudioCache.ensureAfterReading2").to_owned());
        }
    }
    Ok(hex(&hasher.finalize()).eq_ignore_ascii_case(expected))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(64), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

fn touch(path: &Path) {
    if let Ok(file) = File::options().append(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha(bytes: &[u8]) -> String {
        hex(&Sha256::digest(bytes))
    }

    #[test]
    fn same_size_corrupted_cache_is_rebuilt_from_source() {
        let dir = std::env::temp_dir().join(format!("audio-cache-corrupt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = AudioCache::open(&dir).unwrap();
        let source_path = dir.join("source.wav");
        let bytes = b"trusted audio bytes";
        std::fs::write(&source_path, bytes).unwrap();
        let source = AudioSource::file(source_path.clone());
        let expected = sha(bytes);
        let cached = cache.ensure(&source, &expected, "wav").unwrap();
        std::fs::write(&cached.path, b"corrupt audio bytes").unwrap();
        assert_eq!(
            std::fs::metadata(&cached.path).unwrap().len(),
            bytes.len() as u64
        );
        let rebuilt = cache.ensure(&source, &expected, "wav").unwrap();
        assert_eq!(std::fs::read(rebuilt.path).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_copy_that_was_just_read_is_not_read_again_but_others_are() {
        let dir = std::env::temp_dir().join(format!("audio-cache-read-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = AudioCache::open(&dir.join("cache")).unwrap();
        let bytes = b"trusted audio bytes";
        let source = AudioSource::file(dir.join("source.wav"));
        std::fs::write(&source.path, bytes).unwrap();
        let expected = sha(bytes);
        let local = cache.ensure(&source, &expected, "wav").unwrap();
        let ensure = |read: Option<&AudioSource>| {
            cache
                .ensure_after_reading(&source, &expected, "wav", read)
                .unwrap();
            std::fs::read(&local.path).unwrap()
        };

        // 中身を変えて、読み直したかどうかを見分ける（読み直せば元から作り直す）。
        let changed = b"changed audio bytes";
        std::fs::write(&local.path, changed).unwrap();
        assert_eq!(
            ensure(Some(&local)),
            changed,
            "読んだばかりなら読み直さない"
        );
        assert_eq!(
            ensure(Some(&source)),
            bytes,
            "別のファイルを読んでも確かめる"
        );
        std::fs::write(&local.path, changed).unwrap();
        assert_eq!(ensure(None), bytes, "開くときは必ず確かめる");
        // 読んだ後に大きさが変わった・消えたものは使わない。
        std::fs::write(&local.path, b"short").unwrap();
        assert_eq!(ensure(Some(&local)), bytes);
        std::fs::remove_file(&local.path).unwrap();
        assert_eq!(ensure(Some(&local)), bytes);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copies_the_slice_once_and_rejects_a_wrong_hash() {
        let dir = std::env::temp_dir().join(format!("audio-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = AudioCache::open(&dir.join("cache")).unwrap();
        let container = dir.join("p.vdoc");
        std::fs::write(&container, b"HEADERaudio-bytesTAIL").unwrap();
        let inside = AudioSource::slice(&container, audio::ByteSlice { offset: 6, len: 11 }, "wav");

        // 記録と違う内容は写さない（書きかけも残さない）。
        assert!(cache.ensure(&inside, &sha(b"other"), "wav").is_err());
        let remaining_entries = std::fs::read_dir(dir.join("cache"))
            .unwrap()
            .filter_map(Result::ok)
            .count();
        assert_eq!(
            remaining_entries, 0,
            "failed copies must leave no cache payload"
        );

        let local = cache.ensure(&inside, &sha(b"audio-bytes"), "wav").unwrap();
        assert_eq!(std::fs::read(&local.path).unwrap(), b"audio-bytes");
        assert!(local.slice.is_none());
        // 元が無くなっても、ある写しを使う。
        std::fs::remove_file(&container).unwrap();
        assert_eq!(
            cache
                .ensure(&inside, &sha(b"audio-bytes"), "wav")
                .unwrap()
                .path,
            local.path
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod cross_instance_lock_tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn independently_opened_caches_share_the_same_in_process_gate() {
        let dir =
            std::env::temp_dir().join(format!("audio-cache-shared-gate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = AudioCache::open(&dir).unwrap();
        let second = AudioCache::open(&dir).unwrap();
        assert!(Arc::ptr_eq(&first.gate, &second.gate));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cache_lock_file_survives_pruning_and_is_stable() {
        let dir =
            std::env::temp_dir().join(format!("audio-cache-lock-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = AudioCache::open(&dir).unwrap();
        let lock_path = cache.lock_file_path().unwrap();
        {
            let _lock = cache.lock_across_processes().unwrap();
            cache.prune(&dir.join("keep.wav"));
            assert!(lock_path.exists());
        }
        let lock_again = cache.lock_across_processes().unwrap();
        assert!(lock_path.exists());
        drop(lock_again);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn separate_cache_instances_serialize_threads_before_quota_checks() {
        let dir = std::env::temp_dir().join(format!(
            "audio-cache-instance-serialization-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let first = AudioCache::open(&dir).unwrap();
        let second = AudioCache::open(&dir).unwrap();
        let held = first.gate.lock().unwrap();
        let (started_tx, started_rx) = mpsc::channel();
        let (finished_tx, finished_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            let _gate = second.gate.lock().unwrap();
            finished_tx.send(()).unwrap();
        });
        started_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(finished_rx.recv_timeout(Duration::from_millis(50)).is_err());
        drop(held);
        finished_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        worker.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn audio_cache_lock_serializes_across_processes() {
        const CHILD_DIR_ENV: &str = "DESKTOP_ASR_CACHE_LOCK_CHILD_DIR";
        if let Some(raw_dir) = std::env::var_os(CHILD_DIR_ENV) {
            let dir = PathBuf::from(raw_dir);
            std::fs::write(dir.join("child-started"), b"started").unwrap();
            let cache = AudioCache::open(&dir).unwrap();
            let _lock = cache.lock_across_processes().unwrap();
            std::fs::write(dir.join("child-acquired"), b"acquired").unwrap();
            return;
        }

        let dir =
            std::env::temp_dir().join(format!("audio-cache-cross-process-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = AudioCache::open(&dir).unwrap();
        let parent_lock = cache.lock_across_processes().unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("audio_cache_lock_serializes_across_processes")
            .arg("--nocapture")
            .env(CHILD_DIR_ENV, &dir)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();

        let started = dir.join("child-started");
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !started.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            started.exists(),
            "child process did not reach its lock attempt"
        );
        let acquired = dir.join("child-acquired");
        let lock_wait_deadline = std::time::Instant::now() + Duration::from_millis(150);
        while !acquired.exists() && std::time::Instant::now() < lock_wait_deadline {
            assert!(
                child.try_wait().unwrap().is_none(),
                "child exited before acquiring the lock"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !acquired.exists(),
            "child acquired the cache lock while the parent still held it"
        );
        assert!(
            child.try_wait().unwrap().is_none(),
            "child should be blocked on the OS lock"
        );

        drop(parent_lock);
        let status = child.wait().unwrap();
        assert!(status.success(), "child lock worker failed: {status}");
        assert!(dir.join("child-acquired").exists());
        drop(cache);
        let _ = std::fs::remove_dir_all(dir);
    }
}
