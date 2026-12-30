//! .vdoc の保存・読み込み・保存履歴（P0-03, P4-01〜P4-04, AT-012〜AT-014, AT-017）。

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use audio::{AudioSource, JournalFormat, JournalWriter};
use domain::testing::{aligned, chunk, rate, sp, with_speakers};
use domain::{Id16, LineageKind, LineageRecord, SampleRange, SegmentMarks, TranscriptDocument};
use serde_json::Value;
use sha2::{Digest, Sha256};
use vdoc::{
    AppStamp, AudioPayload, BackupOutcome, BackupStore, History, Limits, MAX_BACKUPS,
    MAX_REVISIONS, OpenedProject, ProjectMeta, ProjectSnapshot, RevisionPlan, SaveDurability,
    Speaker, VdocErrorKind, load_revision, open, open_with_limits, save,
};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const RATE: u32 = 16_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vdoc-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn sample(i: u32) -> i16 {
    i16::try_from(i % 20_000).unwrap() - 10_000
}

fn write_wav(path: &Path, frames: u32) {
    let data_len = frames * 2;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        bytes.extend_from_slice(&sample(i).to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

/// Chunk 2 つ・Segment 2 つ（文字時刻・話者の混在・手修正・系譜あり）。音声は 3 秒。
fn document() -> TranscriptDocument {
    let edited = with_speakers(
        2,
        20_000,
        40_000,
        &[
            ("こん", Some(sp('a'))),
            ("にち", Some(sp('b'))),
            ("は", None),
        ],
    );
    let edited = Arc::new(
        (*edited)
            .clone()
            .mark_edited(true)
            .with_marks(SegmentMarks {
                reviewed: true,
                heading: Some("議題".into()),
                note: Some("要確認\n2 行目".into()),
                paragraph: true,
            })
            .with_paragraph_starts(&[2, 4]),
    );
    TranscriptDocument::new(
        rate(),
        vec![chunk(1, 0, 16_000), chunk(2, 16_000, 48_000)],
        vec![aligned(1, 1_000, 15_000, "👨‍👩‍👧あい", Some(sp('a'))), edited],
        vec![Arc::new(LineageRecord {
            kind: LineageKind::ChunkMerge,
            source_ids: vec![Id16::parse("aaaaaaaaaaaaaaab").unwrap()],
            result_ids: vec![Id16::parse("aaaaaaaaaaaaaaac").unwrap()],
        })],
    )
    .unwrap()
}

fn speakers() -> Vec<Speaker> {
    vec![
        Speaker {
            id: sp('a'),
            name: "山田".into(),
            role: None,
        },
        Speaker {
            id: sp('b'),
            name: "佐藤".into(),
            role: None,
        },
    ]
}

fn app() -> AppStamp {
    AppStamp {
        app: "desktop-asr-app".into(),
        version: "0.1.0".into(),
    }
}

fn snapshot(audio: Option<AudioPayload>) -> ProjectSnapshot {
    ProjectSnapshot {
        meta: ProjectMeta {
            project_id: Id16::parse("p00000000000000a").unwrap(),
            title: Some("会議".into()),
            created_at: "2026-12-05T00:00:00Z".into(),
            created_by: app(),
        },
        document: document(),
        speakers: speakers(),
        audio,
        settings: vdoc::ProjectSettings::default(),
        metadata: vdoc::ProjectMetadata::default(),
        preserved: vdoc::Preserved::default(),
        app: app(),
        expected: None,
        revision: RevisionPlan {
            note: None,
            history: History::default(),
            parent: None,
            new_id: revision_id(0),
        },
        changes: vdoc::ChangeLog::default(),
    }
}

fn revision_id(n: u32) -> Id16 {
    Id16::parse(&format!("r{n:015}")).unwrap()
}

fn original(wav: &Path) -> AudioPayload {
    AudioPayload::Original {
        source: AudioSource::file(wav),
        extension: "wav".into(),
        sample_rate: RATE,
        channels: 1,
        frames: 48_000,
        original_name: Some("会議.wav".into()),
    }
}

/// 音声つきの .vdoc を作る。
fn saved(name: &str) -> (PathBuf, PathBuf) {
    let dir = dir(name);
    let wav = dir.join("in.wav");
    write_wav(&wav, 48_000);
    let target = dir.join("p.vdoc");
    save(&target, &snapshot(Some(original(&wav)))).unwrap();
    (dir, target)
}

#[test]
fn 保存して開くと同じ文書と原本のバイト列が戻る() {
    let (dir, target) = saved("roundtrip");
    let opened = open(&target).unwrap();
    let doc = &opened.document;
    let expected = document();
    assert_eq!(doc.chunks(), expected.chunks());
    for (a, b) in doc.segments().iter().zip(expected.segments()) {
        assert!(**a == **b, "{a:?} != {b:?}");
        assert_eq!(a.is_edited(), b.is_edited());
        assert_eq!(a.marks(), b.marks(), "確認済み・見出し・メモも戻る");
    }
    assert_eq!(doc.lineage(), expected.lineage());
    assert_eq!(opened.speakers, speakers());
    assert_eq!(opened.meta.title.as_deref(), Some("会議"));
    assert_eq!(opened.manifest.format_version, "1.8");

    // 原本は無圧縮でバイト列のまま（P0-03: コンテナ内の位置を直接読む）。
    let audio = opened.audio.as_ref().unwrap();
    assert_eq!(audio.meta.entry, "audio/original.wav");
    let mut bytes = vec![0; usize::try_from(audio.slice.len).unwrap()];
    let mut file = File::open(&target).unwrap();
    std::io::Seek::seek(&mut file, std::io::SeekFrom::Start(audio.slice.offset)).unwrap();
    file.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, std::fs::read(dir.join("in.wav")).unwrap());
    assert_eq!(audio.sha256, hex(&Sha256::digest(&bytes)));

    // 途中の位置からデコードできる。
    let mut reader = audio::open_source(&audio.source(&target)).unwrap();
    assert_eq!(reader.frames(), 48_000);
    let mut out = Vec::new();
    reader.read_at(30_000, 4, &mut out).unwrap();
    let expected: Vec<f32> = (30_000..30_004)
        .map(|i| f32::from(sample(i)) / 32_768.0)
        .collect();
    assert_eq!(out, expected);
    // 一時ファイルは残らない。
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

#[test]
fn 開いているvdocの音声から保存し直せて古いハンドルは古い中身を読む() {
    let (dir, target) = saved("resave");
    let opened = open(&target).unwrap();
    let audio = opened.audio.clone().unwrap();
    // 再生中を想定して、置き換え前のファイルを開いたままにする。
    let mut old = File::open(&target).unwrap();
    let old_bytes = std::fs::read(&target).unwrap();

    let mut snap = snapshot(Some(AudioPayload::Original {
        source: audio.source(&target),
        extension: audio.extension.clone(),
        sample_rate: RATE,
        channels: 1,
        frames: 48_000,
        original_name: audio.meta.original_name.clone(),
    }));
    snap.meta.title = Some("会議（改）".into());
    snap.preserved = opened.preserved.clone();
    snap.expected = Some(opened.stamp);
    let outcome = save(&target, &snap).unwrap();
    assert!(
        !matches!(outcome.durability, SaveDurability::Unconfirmed(_)),
        "ファイル本体の同期と置き換えのあと、通常の権限でフォルダを同期できないこと自体は保存失敗にしない: {:?}",
        outcome.durability
    );
    assert_eq!(outcome.project.meta.title.as_deref(), Some("会議（改）"));
    assert_eq!(outcome.project.audio.as_ref().unwrap().sha256, audio.sha256);

    let mut held = Vec::new();
    old.read_to_end(&mut held).unwrap();
    assert_eq!(
        held, old_bytes,
        "置き換え前に開いたハンドルは前の中身を読む"
    );
    assert_eq!(
        open(&target).unwrap().meta.title.as_deref(),
        Some("会議（改）")
    );
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
}

/// `pcm`（ステレオ）を録音ファイルに書いて保存し、保存先・保存した音声・読み直した全体を返す。
fn save_recording(dir: &Path, pcm: &[f32]) -> (PathBuf, vdoc::AudioEntry, Vec<f32>) {
    let journal = dir.join("r.jrn");
    let format = JournalFormat {
        sample_rate: RATE,
        channels: 2,
    };
    let mut writer = JournalWriter::create(&journal, format, 0).unwrap();
    writer.append(pcm);
    writer.persist().unwrap();
    writer.finish().unwrap();
    let target = dir.join("rec.vdoc");
    let payload = AudioPayload::Recording {
        source: AudioSource::file(&journal),
    };
    save(&target, &snapshot(Some(payload))).unwrap();
    let audio = open(&target).unwrap().audio.unwrap();
    let mut reader = audio::open_source(&audio.source(&target)).unwrap();
    let read = audio::read_all(reader.as_mut()).unwrap();
    (target, audio, read)
}

#[test]
fn 録音はflacに圧縮して入れる() {
    let dir = dir("recording");
    // 16 bit のデバイスの値。16 bit で正確に表せるので、読み直した値は完全に一致する。
    let pcm: Vec<f32> = (0..96_000_i32)
        .map(|i| f32::from(i16::try_from(i * 37 % 20_000 - 10_000).unwrap()) / 32_768.0)
        .collect();
    let (target, audio, read) = save_recording(&dir, &pcm);
    assert_eq!(audio.meta.entry, "audio/original.flac");
    assert_eq!((audio.meta.channels, audio.meta.frames), (2, 48_000));
    assert_eq!(read, pcm);
    assert!(audio.slice.len < 96_000 * 4 / 2, "{}", audio.slice.len);

    // 書き出しは 32 bit float の WAV。
    let wav = dir.join("out.wav");
    vdoc::export_audio(
        &audio.source(&target),
        vdoc::AudioFormat::Wav,
        File::create(&wav).unwrap(),
        &wav,
    )
    .unwrap();
    let mut reader = audio::open_audio(&wav).unwrap();
    assert_eq!(audio::read_all(reader.as_mut()).unwrap(), pcm);
}

#[test]
fn 前後を切り取った音声は残す範囲だけを入れる() {
    let (dir, target) = saved("trimmed");
    let audio = open(&target).unwrap().audio.unwrap();
    let keep = |start, end| SampleRange::new(start, end).unwrap();
    let trimmed = |keep| {
        let mut snap = snapshot(Some(AudioPayload::Trimmed {
            source: audio.source(&target),
            keep,
            original_name: audio.meta.original_name.clone(),
        }));
        snap.document = domain::trim::trimmed(&snap.document, keep).unwrap();
        snap
    };
    let copy = dir.join("cut.vdoc");
    save(&copy, &trimmed(keep(1_000, 40_000))).unwrap();
    let cut = open(&copy).unwrap().audio.unwrap();
    assert_eq!(cut.meta.entry, "audio/original.flac");
    assert_eq!(cut.meta.frames, 39_000);
    assert_eq!(cut.meta.original_name.as_deref(), Some("会議.wav"));
    let mut reader = audio::open_source(&cut.source(&copy)).unwrap();
    let expected: Vec<f32> = (1_000..40_000)
        .map(|i| f32::from(sample(i)) / 32_768.0)
        .collect();
    assert_eq!(audio::read_all(reader.as_mut()).unwrap(), expected);

    let before = std::fs::read(&copy).unwrap();
    save(&copy, &trimmed(keep(0, 48_001))).unwrap_err();
    assert_eq!(std::fs::read(&copy).unwrap(), before);
}

#[test]
fn flacで表せない録音はwavで値を変えずに入れる() {
    let dir = dir("recording-loud");
    #[allow(clippy::cast_precision_loss)]
    let mut pcm: Vec<f32> = (0..1_200_000).map(|i| (i % 100) as f32 / 100.0).collect();
    // 圧縮がかなり進んでから見つかる。
    pcm[1_199_000] = 1.25;
    let (_, audio, read) = save_recording(&dir, &pcm);
    assert_eq!(audio.meta.entry, "audio/original.wav");
    assert_eq!((audio.meta.channels, audio.meta.frames), (2, 600_000));
    assert_eq!(read, pcm);
}

#[test]
fn 保存に失敗しても元のファイルは変わらず一時ファイルも残らない() {
    let (dir, target) = saved("failure");
    let before = std::fs::read(&target).unwrap();
    // 音声の読み出し元が無い → 書き込みの途中で失敗。
    let result = save(&target, &snapshot(Some(original(&dir.join("missing.wav")))));
    assert_eq!(result.unwrap_err().kind, VdocErrorKind::Io);
    assert_eq!(std::fs::read(&target).unwrap(), before);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);

    // 文書が音声より長い → 読み直しの検証で失敗。
    let mut snap = snapshot(Some(AudioPayload::Original {
        source: AudioSource::file(dir.join("in.wav")),
        extension: "wav".into(),
        sample_rate: RATE,
        channels: 1,
        frames: 10_000,
        original_name: None,
    }));
    snap.expected = None;
    let error = save(&target, &snap).unwrap_err();
    assert_eq!(error.kind, VdocErrorKind::Reference, "{error}");
    assert_eq!(std::fs::read(&target).unwrap(), before);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
}

#[test]
fn 開いた後に外部で更新されたら上書きしない() {
    let (_dir, target) = saved("conflict");
    let opened = open(&target).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&target)
        .unwrap();
    file.write_all(b"x").unwrap();
    drop(file);
    let changed = std::fs::read(&target).unwrap();
    let mut snap = snapshot(None);
    snap.expected = Some(opened.stamp);
    assert_eq!(
        save(&target, &snap).unwrap_err().kind,
        VdocErrorKind::Conflict
    );
    assert_eq!(std::fs::read(&target).unwrap(), changed);
}

/// ROBUST-001: 大きさと更新日時を保ったままの書き換えも、保存前に見つける。
#[test]
fn 大きさと日時が同じままの書き換えでも上書きしない() {
    let (_dir, target) = saved("same-size-mtime");
    let opened = open(&target).unwrap();
    let modified = std::fs::metadata(&target).unwrap().modified().unwrap();
    let mut bytes = std::fs::read(&target).unwrap();
    let at = bytes.len() - 30; // ZIP の中央ディレクトリ（末尾）の中
    bytes[at] ^= 0x55;
    std::fs::write(&target, &bytes).unwrap();
    File::options()
        .write(true)
        .open(&target)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let meta = std::fs::metadata(&target).unwrap();
    assert_eq!(
        (meta.len(), meta.modified().unwrap()),
        (opened.stamp.len, modified)
    );

    let mut snap = snapshot(None);
    snap.expected = Some(opened.stamp);
    assert_eq!(
        save(&target, &snap).unwrap_err().kind,
        VdocErrorKind::Conflict
    );
    assert_eq!(std::fs::read(&target).unwrap(), bytes);
}

/// ROBUST-001: 日時を保つ複製で置き換えられた（一時ファイル + rename、削除して作り直し）ことも見つける。
#[cfg(unix)]
#[test]
fn 日時を保った別ファイルへの置き換えも上書きしない() {
    for recreate in [false, true] {
        let (dir, target) = saved(if recreate { "recreated" } else { "replaced" });
        let opened = open(&target).unwrap();
        let meta = std::fs::metadata(&target).unwrap();
        let bytes = std::fs::read(&target).unwrap();
        let replacement = dir.join("other.vdoc");
        std::fs::write(&replacement, &bytes).unwrap();
        File::options()
            .write(true)
            .open(&replacement)
            .unwrap()
            .set_modified(meta.modified().unwrap())
            .unwrap();
        if recreate {
            std::fs::remove_file(&target).unwrap();
        }
        std::fs::rename(&replacement, &target).unwrap();

        let mut snap = snapshot(None);
        snap.expected = Some(opened.stamp);
        assert_eq!(
            save(&target, &snap).unwrap_err().kind,
            VdocErrorKind::Conflict,
            "recreate={recreate}"
        );
    }
}

#[test]
fn 続けて保存しても自分の保存は競合にならない() {
    let (_dir, target) = saved("own-saves");
    let mut stamp = open(&target).unwrap().stamp;
    for _ in 0..3 {
        let mut snap = snapshot(None);
        snap.expected = Some(stamp);
        stamp = save(&target, &snap).unwrap().project.stamp;
        assert_eq!(open(&target).unwrap().stamp, stamp);
    }
}

// ---- 改変したコンテナ ----

type Entries = Vec<(String, Vec<u8>, CompressionMethod)>;

fn entries(path: &Path) -> Entries {
    let mut zip = ZipArchive::new(File::open(path).unwrap()).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut f = zip.by_index(i).unwrap();
            let mut bytes = Vec::new();
            f.read_to_end(&mut bytes).unwrap();
            (f.name().to_owned(), bytes, f.compression())
        })
        .collect()
}

fn write_entries(path: &Path, entries: &Entries) {
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    for (name, bytes, method) in entries {
        zip.start_file(
            name.as_str(),
            SimpleFileOptions::default().compression_method(*method),
        )
        .unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

fn json(entries: &Entries, name: &str) -> Value {
    let (_, bytes, _) = entries.iter().find(|(n, _, _)| n == name).unwrap();
    serde_json::from_slice(bytes).unwrap()
}

fn set_json(entries: &mut Entries, name: &str, value: &Value) {
    let entry = entries.iter_mut().find(|(n, _, _)| n == name).unwrap();
    entry.1 = serde_json::to_vec(value).unwrap();
}

/// Manifest の大きさ・チェックサムを中身に合わせ直す。
fn fix_manifest(entries: &mut Entries) {
    let mut manifest = json(entries, "manifest.json");
    let list = manifest["entries"].as_array_mut().unwrap();
    for item in list.iter_mut() {
        let name = item["path"].as_str().unwrap().to_owned();
        if let Some((_, bytes, _)) = entries.iter().find(|(n, _, _)| *n == name) {
            item["size"] = bytes.len().into();
            item["sha256"] = hex(&Sha256::digest(bytes)).into();
        }
    }
    set_json(entries, "manifest.json", &manifest);
}

/// 改変して書き直し、開いた結果の失敗の種類を返す。
fn tampered(
    name: &str,
    change: impl FnOnce(&mut Entries),
) -> Result<vdoc::OpenedProject, VdocErrorKind> {
    let (dir, target) = saved(name);
    let mut list = entries(&target);
    change(&mut list);
    let path = dir.join("t.vdoc");
    write_entries(&path, &list);
    let before = std::fs::read(&path).unwrap();
    let result = open(&path).map_err(|e| e.kind);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "読み込みは原本を変えない"
    );
    result
}

fn add_entry(list: &mut Entries, name: &str, bytes: &[u8]) {
    list.push((name.into(), bytes.to_vec(), CompressionMethod::Deflated));
    let mut manifest = json(list, "manifest.json");
    manifest["entries"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "path": name, "size": 0, "sha256": "0".repeat(64),
            "compression": "deflated", "required": false
        }));
    set_json(list, "manifest.json", &manifest);
    fix_manifest(list);
}

#[test]
fn 知らない項目とエントリは保存し直しても残る() {
    let opened = tampered("unknown", |list| {
        let mut project = json(list, "project.json");
        project["futureField"] = serde_json::json!({"a": 1});
        set_json(list, "project.json", &project);
        let mut manifest = json(list, "manifest.json");
        manifest["formatVersion"] = "1.9".into();
        manifest["signedBy"] = "someone".into();
        set_json(list, "manifest.json", &manifest);
        add_entry(list, "processing/future.json", b"{\"x\":true}");
    })
    .unwrap();
    let target = opened.path.clone();
    let mut snap = snapshot(None);
    snap.preserved = opened.preserved.clone();
    snap.expected = Some(opened.stamp);
    let reopened = save(&target, &snap).unwrap().project;
    let list = entries(&target);
    assert_eq!(json(&list, "project.json")["futureField"]["a"], 1);
    assert_eq!(json(&list, "manifest.json")["signedBy"], "someone");
    assert_eq!(
        json(&list, "manifest.json")["formatVersion"],
        "1.9",
        "saving a newer compatible Minor must not downgrade its format marker"
    );
    assert_eq!(json(&list, "processing/future.json")["x"], true);
    assert_eq!(reopened.preserved.unknown_entries.len(), 1);
}

/// 足すと桁あふれする範囲でも、異常終了せずに断る。
#[test]
fn 話者の範囲が不正なファイルは開かない() {
    for (from, len) in [
        (0, 0),
        (1, 1),
        (0, u64::MAX),
        (1, u64::MAX),
        (u64::MAX, 1),
        (u64::MAX, u64::MAX),
    ] {
        for first in [true, false] {
            let error = tampered(&format!("span-{from}-{len}-{first}"), |list| {
                let mut file = json(list, "transcript/transcript.json");
                let spans = file["segments"][0]["speakers"].as_array_mut().unwrap();
                let span = serde_json::json!({ "from": from, "len": len });
                if first {
                    spans[0] = span;
                } else {
                    spans[0]["len"] = 1.into();
                    spans.insert(1, span);
                    spans.truncate(2);
                }
                set_json(list, "transcript/transcript.json", &file);
                fix_manifest(list);
            })
            .unwrap_err();
            // 32 bit では、数として読めない段階で断る。
            assert!(
                matches!(error, VdocErrorKind::Reference | VdocErrorKind::Schema),
                "{from}+{len}: {error:?}"
            );
        }
    }
}

#[test]
fn 新しいminorは開けて新しいmajorは開かない() {
    assert!(
        tampered("minor", |list| {
            let mut m = json(list, "manifest.json");
            m["formatVersion"] = "1.9".into();
            set_json(list, "manifest.json", &m);
        })
        .is_ok()
    );
    assert_eq!(
        tampered("major", |list| {
            let mut m = json(list, "manifest.json");
            m["formatVersion"] = "2.0".into();
            set_json(list, "manifest.json", &m);
        })
        .unwrap_err(),
        VdocErrorKind::UnsupportedVersion
    );
}

#[test]
fn 危険なエントリ名と重複とmanifest外のエントリは拒否する() {
    for (i, name) in [
        "../evil.json",
        "/abs.json",
        "a\\b.json",
        "c:/x.json",
        "a//b.json",
        "a/./b",
    ]
    .into_iter()
    .enumerate()
    {
        let result = tampered(&format!("slip{i}"), |list| {
            list.push((name.into(), b"{}".to_vec(), CompressionMethod::Deflated));
        });
        assert_eq!(result.unwrap_err(), VdocErrorKind::Unsafe, "{name}");
    }
    assert_eq!(
        tampered("dup", |list| {
            list.push((
                "Project.json".into(),
                b"{}".to_vec(),
                CompressionMethod::Deflated,
            ));
        })
        .unwrap_err(),
        VdocErrorKind::Unsafe
    );
    assert_eq!(
        tampered("stray", |list| {
            list.push((
                "extra.json".into(),
                b"{}".to_vec(),
                CompressionMethod::Deflated,
            ));
        })
        .unwrap_err(),
        VdocErrorKind::Unsafe
    );
}

#[test]
fn 展開爆弾と過大な件数は拒否する() {
    assert_eq!(
        tampered("bomb", |list| {
            add_entry(list, "processing/zeros.json", &vec![b' '; 64 << 20]);
        })
        .unwrap_err(),
        VdocErrorKind::Unsafe
    );
    let (_dir, target) = saved("limits");
    let limits = Limits {
        max_entries: 3,
        ..Limits::default()
    };
    assert_eq!(
        open_with_limits(&target, &limits).unwrap_err().kind,
        VdocErrorKind::Unsafe
    );
    let limits = Limits {
        max_json_depth: 2,
        ..Limits::default()
    };
    assert_eq!(
        open_with_limits(&target, &limits).unwrap_err().kind,
        VdocErrorKind::Unsafe
    );
    // 境界ちょうどは開ける。
    let entries = entries(&target).len();
    let limits = Limits {
        max_entries: entries,
        ..Limits::default()
    };
    assert!(open_with_limits(&target, &limits).is_ok());
}

#[test]
fn 壊れた中身と欠けた必須エントリを検出する() {
    // Manifest を合わせ直さずに中身を変える → チェックサム不一致。
    assert_eq!(
        tampered("sha", |list| {
            let mut s = json(list, "speakers/speakers.json");
            s["speakers"][0]["name"] = "改ざん".into();
            set_json(list, "speakers/speakers.json", &s);
        })
        .unwrap_err(),
        VdocErrorKind::Corrupt
    );
    assert_eq!(
        tampered("missing", |list| {
            list.retain(|(n, _, _)| n != "transcript/alignment.json");
            let mut m = json(list, "manifest.json");
            m["entries"]
                .as_array_mut()
                .unwrap()
                .retain(|e| e["path"] != "transcript/alignment.json");
            set_json(list, "manifest.json", &m);
        })
        .unwrap_err(),
        VdocErrorKind::Corrupt
    );
    assert_eq!(
        tampered("audio", |list| {
            let audio = list
                .iter_mut()
                .find(|(n, _, _)| n.starts_with("audio/"))
                .unwrap();
            audio.1[100] ^= 0xff;
        })
        .unwrap_err(),
        VdocErrorKind::Corrupt
    );
    // CRC: 書いた後のバイトを直接壊す。
    let (dir, target) = saved("crc");
    let opened = open(&target).unwrap();
    let mut bytes = std::fs::read(&target).unwrap();
    let at = usize::try_from(opened.audio.unwrap().slice.offset).unwrap() + 200;
    bytes[at] ^= 0xff;
    let broken = dir.join("broken.vdoc");
    std::fs::write(&broken, bytes).unwrap();
    assert_eq!(open(&broken).unwrap_err().kind, VdocErrorKind::Corrupt);
    // ZIP でない。
    std::fs::write(&broken, b"not a zip").unwrap();
    assert_eq!(open(&broken).unwrap_err().kind, VdocErrorKind::NotVdoc);
}

type Case = (&'static str, &'static str, fn(&mut Value), VdocErrorKind);

#[test]
fn 参照の切れた文書は拒否する() {
    let fixed = |name: &str, file: &'static str, edit: fn(&mut Value)| {
        tampered(name, |list| {
            let mut value = json(list, file);
            edit(&mut value);
            set_json(list, file, &value);
            fix_manifest(list);
        })
    };
    let cases: [Case; 6] = [
        (
            "speaker",
            "speakers/speakers.json",
            |v| {
                v["speakers"].as_array_mut().unwrap().pop();
            },
            VdocErrorKind::Reference,
        ),
        (
            "chunk-out",
            "chunks/chunks.json",
            |v| {
                v["chunks"][1]["end"] = 999_999.into();
            },
            VdocErrorKind::Reference,
        ),
        (
            "align",
            "transcript/alignment.json",
            |v| {
                v["segments"][0]["chars"][0]["index"] = 99.into();
            },
            VdocErrorKind::Reference,
        ),
        (
            "span",
            "transcript/transcript.json",
            |v| {
                v["segments"][1]["speakers"][0]["len"] = 1.into();
            },
            VdocErrorKind::Reference,
        ),
        (
            "badid",
            "transcript/transcript.json",
            |v| {
                v["segments"][0]["id"] = "NOT-AN-ID".into();
            },
            VdocErrorKind::Reference,
        ),
        (
            "schema",
            "chunks/chunks.json",
            |v| {
                v["chunks"][0]["start"] = "zero".into();
            },
            VdocErrorKind::Schema,
        ),
    ];
    for (name, file, edit, kind) in cases {
        assert_eq!(fixed(name, file, edit).unwrap_err(), kind, "{name}");
    }
}

// ---- 保存履歴（P4-04, AT-014） ----

/// 開いたファイルへ、話者の名前を `name` にして保存し直す。
fn resave(opened: &OpenedProject, name: &str, parent: Option<Id16>, new_id: Id16) -> OpenedProject {
    let mut snap = snapshot(opened.audio.as_ref().map(|a| AudioPayload::Original {
        source: a.source(&opened.path),
        extension: a.extension.clone(),
        sample_rate: a.meta.sample_rate,
        channels: a.meta.channels,
        frames: a.meta.frames,
        original_name: a.meta.original_name.clone(),
    }));
    snap.speakers[0].name = name.into();
    snap.preserved = opened.preserved.clone();
    snap.expected = Some(opened.stamp);
    snap.revision = RevisionPlan {
        note: None,
        history: opened.history.clone(),
        parent,
        new_id,
    };
    save(&opened.path, &snap).unwrap().project
}

fn blob_count(path: &Path) -> usize {
    entries(path)
        .iter()
        .filter(|(n, _, _)| n.starts_with("history/blobs/"))
        .count()
}

#[test]
fn 保存ごとにrevisionを記録し同じ中身は共有する() {
    let (_dir, target) = saved("revisions");
    let first = open(&target).unwrap();
    assert_eq!(first.history.revisions.len(), 1);
    assert_eq!(first.history.current, Some(revision_id(0)));
    assert_eq!(first.history.revisions[0].changed.len(), 5);
    assert_eq!(blob_count(&target), 5);

    // 中身が同じ保存では増やさない。
    let same = resave(&first, "山田", Some(revision_id(0)), revision_id(1));
    assert_eq!(same.history, first.history);

    let second = resave(&same, "鈴木", Some(revision_id(0)), revision_id(2));
    let revisions = &second.history.revisions;
    assert_eq!(revisions.len(), 2);
    assert_eq!(revisions[1].id, revision_id(2));
    assert_eq!(revisions[1].parent, Some(revision_id(0)));
    assert_eq!(revisions[1].generation, 2);
    assert_eq!(revisions[1].changed, vec!["speakers/speakers.json"]);
    assert_eq!(second.history.current, Some(revision_id(2)));
    // 変わったのは話者のファイルだけなので、中身は 1 つ増えるだけ。
    assert_eq!(blob_count(&target), 6);

    // 前の Revision を読める（ファイルは変えない）。
    let before = std::fs::read(&target).unwrap();
    let old = load_revision(&target, revision_id(0)).unwrap();
    assert_eq!(old.speakers, speakers());
    assert_eq!(old.document.chunks(), document().chunks());
    assert_eq!(old.document.segments().len(), document().segments().len());
    assert_eq!(
        load_revision(&target, revision_id(2)).unwrap().speakers[0].name,
        "鈴木"
    );
    assert_eq!(
        load_revision(&target, revision_id(9)).unwrap_err().kind,
        VdocErrorKind::Reference
    );
    assert_eq!(std::fs::read(&target).unwrap(), before);
}

/// 4 GB を超える音声が入った文書の 2 回目以降の保存（実機の 3 時間 15 分の文字起こしで失敗した）。
///
/// `cargo test --release -p vdoc --test vdoc -- --ignored`
#[test]
#[ignore = "空き容量を約 13 GB 使う"]
fn 音声が4gbを超えても保存履歴を引き継いで続けて保存できる() {
    let dir = dir("over-4gb");
    let (wav, target) = (dir.join("in.wav"), dir.join("p.vdoc"));
    let size = (1u64 << 32) + (1 << 20);
    File::create(&wav).unwrap().set_len(size).unwrap();
    save(&target, &snapshot(Some(original(&wav)))).unwrap();

    let mut opened = open(&target).unwrap();
    for (n, name) in [(1, "鈴木"), (2, "田中"), (3, "高橋")] {
        let parent = opened.history.current;
        opened = resave(&opened, name, parent, revision_id(n));
    }
    assert_eq!(opened.history.revisions.len(), 4);
    assert_eq!(opened.audio.as_ref().unwrap().slice.len, size);
    assert_eq!(
        load_revision(&target, revision_id(0)).unwrap().speakers,
        speakers()
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn revisionは最大10件で戻した基点と親を残し参照切れを作らない() {
    let (_dir, target) = saved("prune");
    let mut opened = open(&target).unwrap();
    for n in 1..=12 {
        let parent = opened.history.current;
        opened = resave(&opened, &format!("話者{n}"), parent, revision_id(n));
    }
    let history = &opened.history;
    assert_eq!(history.revisions.len(), MAX_REVISIONS);
    assert_eq!(history.revisions[0].id, revision_id(3));
    assert_eq!(history.revisions[0].parent, None, "消した親は指さない");
    // 古い Revision へ戻して保存: 戻した Revision が親になり、枝刈りでも消えない。
    let base = history.revisions[0].id;
    let restored = load_revision(&target, base).unwrap();
    assert_eq!(restored.speakers[0].name, "話者3");
    let branched = resave(&opened, "分岐", Some(base), revision_id(20));
    let history = &branched.history;
    assert_eq!(history.revisions.len(), MAX_REVISIONS);
    assert!(history.get(base).is_some(), "戻した基点は残す");
    assert_eq!(history.get(revision_id(20)).unwrap().parent, Some(base));
    assert!(
        history.get(revision_id(4)).is_none(),
        "最古の別の Revision を消す"
    );
    for revision in &history.revisions {
        if let Some(parent) = revision.parent {
            assert!(history.get(parent).is_some());
        }
        load_revision(&target, revision.id).unwrap();
    }
    // 残す Revision の中身だけを持つ。
    let referenced: std::collections::HashSet<String> = entries(&target)
        .iter()
        .filter(|(n, _, _)| n.starts_with("history/blobs/"))
        .map(|(n, _, _)| n.clone())
        .collect();
    assert_eq!(referenced.len(), 4 + history.revisions.len());
}

#[test]
fn 壊れた保存履歴は検出する() {
    let make = |name: &str| {
        let (_dir, target) = saved(name);
        let first = open(&target).unwrap();
        resave(&first, "佐藤", Some(revision_id(0)), revision_id(1));
        target
    };
    let tamper = |name: &str, change: &dyn Fn(&mut Entries)| {
        let target = make(name);
        let mut list = entries(&target);
        change(&mut list);
        write_entries(&target, &list);
        open(&target).map(drop).map_err(|e| e.kind)
    };
    // 中身を書き換えた（Manifest の SHA-256 と合わない）。
    assert_eq!(
        tamper("blob-sha", &|list| {
            let blob = list
                .iter_mut()
                .find(|(n, _, _)| n.starts_with("history/blobs/"))
                .unwrap();
            blob.1.push(b' ');
        }),
        Err(VdocErrorKind::Corrupt)
    );
    // Manifest も合わせて書き換えた（名前の SHA-256 と合わない）。
    assert_eq!(
        tamper("blob-name", &|list| {
            let blob = list
                .iter_mut()
                .find(|(n, _, _)| n.starts_with("history/blobs/"))
                .unwrap();
            blob.1.push(b' ');
            fix_manifest(list);
        }),
        Err(VdocErrorKind::Corrupt)
    );
    // 親が無い・中身が無い・今の Revision が無い。
    let edits: [fn(&mut Value); 3] = [
        |h| h["revisions"][1]["parent"] = "zzzzzzzzzzzzzzzz".into(),
        |h| h["revisions"][0]["files"]["chunks/chunks.json"] = "0".repeat(64).into(),
        |h| h["current"] = "zzzzzzzzzzzzzzzz".into(),
    ];
    for (n, edit) in edits.into_iter().enumerate() {
        assert_eq!(
            tamper(&format!("history-{n}"), &|list| {
                let mut h = json(list, "history/revisions.json");
                edit(&mut h);
                set_json(list, "history/revisions.json", &h);
                fix_manifest(list);
            }),
            Err(VdocErrorKind::Reference),
            "case {n}"
        );
    }
    // 版 1.0（履歴が無い）ファイルは開けて、履歴は空。
    let target = make("v10");
    let mut list = entries(&target);
    list.retain(|(n, _, _)| !n.starts_with("history/blobs/") && n != "history/revisions.json");
    let mut m = json(&list, "manifest.json");
    m["formatVersion"] = "1.0".into();
    m["entries"].as_array_mut().unwrap().retain(|e| {
        let p = e["path"].as_str().unwrap();
        !p.starts_with("history/blobs/") && p != "history/revisions.json"
    });
    set_json(&mut list, "manifest.json", &m);
    write_entries(&target, &list);
    assert_eq!(open(&target).unwrap().history, History::default());
}

// ---- バックアップ（P4-04, AT-015） ----

#[test]
fn バックアップは検証して作り変わらなければ作らず最大10世代() {
    let (dir, target) = saved("backup");
    let store = BackupStore::open(&dir.join("backups")).unwrap();
    let project = open(&target).unwrap();
    let id = project.meta.project_id;
    let BackupOutcome::Created { info, pruned, .. } = store.create(&target, id).unwrap() else {
        panic!("作る");
    };
    assert_eq!(pruned, Vec::<vdoc::BackupInfo>::new());
    assert_eq!(info.generation, 1);
    assert_eq!(info.size, std::fs::metadata(&target).unwrap().len());
    assert_eq!(store.list(id), vec![info.clone()]);
    store.verify(&info).unwrap();
    // 変わっていなければ作らない。
    assert_eq!(
        store.create(&target, id).unwrap(),
        BackupOutcome::Unchanged(info.clone())
    );

    let mut opened = project;
    let mut created = vec![info];
    for n in 1..=11 {
        let parent = opened.history.current;
        opened = resave(&opened, &format!("話者{n}"), parent, revision_id(n));
        match store.create(&target, id).unwrap() {
            BackupOutcome::Created { info, pruned, .. } => {
                if created.len() >= MAX_BACKUPS {
                    assert_eq!(pruned, vec![created[created.len() - MAX_BACKUPS].clone()]);
                }
                created.push(info);
            }
            BackupOutcome::Unchanged(_) => panic!("変わっている"),
        }
    }
    let list = store.list(id);
    assert_eq!(list.len(), MAX_BACKUPS);
    assert_eq!(list, created[created.len() - MAX_BACKUPS..]);
    assert_eq!(list.last().unwrap().generation, 12);
    // 別のプロジェクトとして作ろうとしたら有効にしない。
    let other = Id16::parse("zzzzzzzzzzzzzzzz").unwrap();
    assert_eq!(
        store.create(&target, other).unwrap_err().kind,
        VdocErrorKind::Reference
    );
    assert_eq!(store.list(other), Vec::<vdoc::BackupInfo>::new());
}

fn create_backup(store: &BackupStore, target: &Path, id: Id16) -> vdoc::BackupInfo {
    match store.create(target, id).unwrap() {
        BackupOutcome::Created { info, .. } => info,
        BackupOutcome::Unchanged(_) => panic!("作る"),
    }
}

/// `dir` の、拡張子ごとのファイルの数（`.audio`・`.part`・`.vdoc`・`.json`）。
fn backup_files(dir: &Path) -> [usize; 4] {
    ["audio", "part", "vdoc", "json"].map(|ext| {
        std::fs::read_dir(dir)
            .unwrap()
            .filter(|e| e.as_ref().unwrap().path().extension() == Some(ext.as_ref()))
            .count()
    })
}

fn flip_middle(path: &Path) {
    let mut bytes = std::fs::read(path).unwrap();
    let at = bytes.len() / 2;
    bytes[at] ^= 0xff;
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn 元のファイルのバックアップだけを消せる() {
    let (dir, target) = saved("forget");
    let store = BackupStore::open(&dir.join("backups")).unwrap();
    let id = open(&target).unwrap().meta.project_id;
    create_backup(&store, &target, id);
    let copy = dir.join("copy.vdoc");
    std::fs::copy(&target, &copy).unwrap();
    let kept = create_backup(&store, &copy, id);
    store.forget_source(id, &target);
    assert_eq!(store.list(id), vec![kept.clone()]);
    store.verify(&kept).unwrap();
    store.forget_source(id, &copy);
    let left = std::fs::read_dir(store.root().join(id.as_str())).unwrap();
    assert_eq!(left.count(), 0, "共有していた音声も消す");
}

#[test]
fn バックアップは検査してから復元し元のファイルを別名で残す() {
    let (dir, target) = saved("restore");
    let store = BackupStore::open(&dir.join("backups")).unwrap();
    let first = open(&target).unwrap();
    let id = first.meta.project_id;
    let original = std::fs::read(&target).unwrap();
    let info = create_backup(&store, &target, id);
    resave(&first, "鈴木", Some(revision_id(0)), revision_id(1));
    let newer = std::fs::read(&target).unwrap();

    let outcome = store.restore(&info, &target).unwrap();
    assert_eq!(
        std::fs::read(&target).unwrap(),
        original,
        "元とバイト単位で同じ"
    );
    let kept = outcome.kept.unwrap();
    assert_eq!(kept.file_name().unwrap(), "p (復元前).vdoc");
    assert_eq!(std::fs::read(&kept).unwrap(), newer);
    assert_eq!(open(&target).unwrap().speakers, speakers());
    assert_eq!(vdoc::find_leftovers(&dir), Vec::<PathBuf>::new());

    // 壊れたバックアップは復元しない（復元先は変えない）。
    flip_middle(&store.path_of(&info));
    assert_eq!(
        store.verify(&info).unwrap_err().kind,
        VdocErrorKind::Corrupt
    );
    for path in [dir.join("new.vdoc"), target.clone()] {
        assert_eq!(
            store.restore(&info, &path).unwrap_err().kind,
            VdocErrorKind::Corrupt
        );
    }
    assert!(!dir.join("new.vdoc").exists());
    assert_eq!(std::fs::read(&target).unwrap(), original);
    assert_eq!(vdoc::find_leftovers(&dir), Vec::<PathBuf>::new());
}

#[test]
fn バックアップの音声は世代の間で1つだけ持ち壊れたら元から直す() {
    let (dir, target) = saved("backup-shared");
    let store = BackupStore::open(&dir.join("backups")).unwrap();
    let first = open(&target).unwrap();
    let id = first.meta.project_id;
    let original = std::fs::read(&target).unwrap();
    let a = create_backup(&store, &target, id);
    let audio = store.audio_path(&a).unwrap();
    let folder = audio.parent().unwrap().to_path_buf();
    assert_eq!(
        std::fs::metadata(&audio).unwrap().len(),
        first.audio.as_ref().unwrap().slice.len
    );

    let second = resave(&first, "鈴木", Some(revision_id(0)), revision_id(1));
    let b = create_backup(&store, &target, id);
    assert_eq!(store.audio_path(&b), Some(audio.clone()));
    assert_eq!(backup_files(&folder), [1, 2, 0, 2]);

    // 音声が壊れても、元の .vdoc に同じ音声があれば復元できる。
    flip_middle(&audio);
    assert!(store.verify(&a).is_err());
    let copy = dir.join("copy.vdoc");
    store.restore(&a, &copy).unwrap();
    assert_eq!(std::fs::read(&copy).unwrap(), original);
    // 次のバックアップで直り、前の世代も元どおり検査に通る。
    let third = resave(&second, "高橋", Some(revision_id(1)), revision_id(2));
    let c = create_backup(&store, &target, id);
    for info in [&a, &b, &c] {
        store.verify(info).unwrap();
    }
    // 音声のファイルが無くなったら、文書が変わっていなくても作り直す。
    std::fs::remove_file(&audio).unwrap();
    create_backup(&store, &target, id);
    store.verify(&a).unwrap();

    // 元の .vdoc の音声も壊れていれば復元せず、元が壊れたままのバックアップもしない。
    flip_middle(&audio);
    std::fs::remove_file(&copy).unwrap();
    let at = usize::try_from(third.audio.as_ref().unwrap().slice.offset).unwrap() + 100;
    let mut bytes = std::fs::read(&target).unwrap();
    bytes[at] ^= 0xff;
    std::fs::write(&target, bytes).unwrap();
    assert_eq!(
        store.restore(&a, &copy).unwrap_err().kind,
        VdocErrorKind::Corrupt
    );
    assert!(!copy.exists());
    let count = store.list(id).len();
    assert!(store.create(&target, id).is_err());
    assert_eq!(store.list(id).len(), count);
}

#[test]
fn 止めたバックアップは何も残さず_次は作れる() {
    let (dir, target) = saved("backup-stopped");
    let store = BackupStore::open(&dir.join("backups")).unwrap();
    let id = open(&target).unwrap().meta.project_id;
    let stop = std::sync::atomic::AtomicBool::new(true);
    assert_eq!(
        store.create_until(&target, id, &stop).unwrap_err().kind,
        VdocErrorKind::Io
    );
    let folder = dir.join("backups").join(id.as_str());
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    let info = create_backup(&store, &target, id);
    store.verify(&info).unwrap();
}

#[test]
fn 使う世代が無くなった音声は消す() {
    let (dir, target) = saved("backup-replaced");
    let store = BackupStore::open(&dir.join("backups")).unwrap();
    let id = open(&target).unwrap().meta.project_id;
    let old = store
        .audio_path(&create_backup(&store, &target, id))
        .unwrap();
    // 同じプロジェクトで音声が替わった（録音に置き換えた）。
    let journal = dir.join("r.jrn");
    let format = JournalFormat {
        sample_rate: RATE,
        channels: 1,
    };
    let mut writer = JournalWriter::create(&journal, format, 0).unwrap();
    writer.append(&vec![0.25; 60_000]);
    writer.persist().unwrap();
    writer.finish().unwrap();
    for n in 0..MAX_BACKUPS {
        assert!(old.exists(), "{n}: まだ使う世代がある");
        let payload = AudioPayload::Recording {
            source: AudioSource::file(&journal),
        };
        let mut snap = snapshot(Some(payload));
        snap.meta.title = Some(format!("{n}"));
        save(&target, &snap).unwrap();
        let info = create_backup(&store, &target, id);
        assert_ne!(store.audio_path(&info), Some(old.clone()));
    }
    assert!(!old.exists());
    assert_eq!(
        backup_files(old.parent().unwrap()),
        [1, MAX_BACKUPS, 0, MAX_BACKUPS]
    );
}

#[test]
fn 前の版の完全な複製は1つずつ音声を共有する形に直す() {
    let (dir, target) = saved("backup-compact");
    let store = BackupStore::open(&dir.join("backups")).unwrap();
    let mut opened = open(&target).unwrap();
    let id = opened.meta.project_id;
    // 前の版の置き方（完全な複製と、音声の項目の無い記録）にする。
    let mut old = Vec::new();
    for n in 1..=3 {
        let mut info = create_backup(&store, &target, id);
        let bytes = std::fs::read(&target).unwrap();
        let part = store.path_of(&info);
        std::fs::remove_file(&part).unwrap();
        std::fs::remove_file(store.audio_path(&info).unwrap()).unwrap();
        info.audio = None;
        std::fs::write(store.path_of(&info), &bytes).unwrap();
        std::fs::write(
            part.with_extension("json"),
            serde_json::to_vec(&info).unwrap(),
        )
        .unwrap();
        old.push((info, bytes));
        opened = resave(
            &opened,
            &format!("話者{n}"),
            Some(revision_id(n - 1)),
            revision_id(n),
        );
    }
    let folder = store.path_of(&old[0].0).parent().unwrap().to_path_buf();
    assert_eq!(backup_files(&folder), [0, 0, 3, 3]);
    assert_eq!(store.list(id).len(), 3, "前の版の世代も一覧に出る");
    let out = dir.join("out.vdoc");
    store.restore(&old[0].0, &out).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), old[0].1);

    // 壊れた世代は消さずに残す。
    flip_middle(&store.path_of(&old[1].0));
    assert!(store.compact(id).unwrap());
    assert_eq!(backup_files(&folder), [1, 1, 2, 3], "新しいものから");
    assert!(store.compact(id).unwrap());
    assert!(!store.compact(id).unwrap());
    assert_eq!(backup_files(&folder), [1, 2, 1, 3]);
    // 直す前に読んだ一覧の世代でも復元でき、元の複製と同じになる。
    for (info, bytes) in [&old[0], &old[2]] {
        std::fs::remove_file(&out).unwrap();
        store.restore(info, &out).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), *bytes);
    }
}

// ---- 残った一時ファイルの回収（AT-012） ----

#[test]
fn 残った一時ファイルを検査して別名で回収し元のvdocは変えない() {
    let (dir, target) = saved("leftover");
    let good = dir.join(".vdoc-save-00000000000000aa.tmp");
    let bad = dir.join(".vdoc-save-00000000000000bb.tmp");
    std::fs::copy(&target, &good).unwrap();
    let bytes = std::fs::read(&target).unwrap();
    std::fs::write(&bad, &bytes[..bytes.len() / 3]).unwrap();
    std::fs::write(dir.join(".vdoc-save-x.tmp"), b"").unwrap();
    std::fs::write(dir.join("other.tmp"), b"").unwrap();

    assert_eq!(vdoc::find_leftovers(&dir), vec![good.clone(), bad.clone()]);
    vdoc::inspect_leftover(&good).unwrap();
    assert!(vdoc::inspect_leftover(&bad).is_err());
    assert!(vdoc::recover_leftover(&bad, &target).is_err());
    assert!(bad.exists(), "検査に通らなくても消さない");

    let before = std::fs::read(&target).unwrap();
    let recovered = vdoc::recover_leftover(&good, &target).unwrap();
    assert_eq!(recovered, dir.join("p (復旧).vdoc"));
    assert!(!good.exists());
    open(&recovered).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), before);

    assert_eq!(
        vdoc::discard_leftover(&target).unwrap_err().kind,
        VdocErrorKind::Unsafe
    );
    vdoc::discard_leftover(&bad).unwrap();
    assert_eq!(vdoc::find_leftovers(&dir), Vec::<PathBuf>::new());
    assert!(target.exists());
}

// ---- プロジェクトの ASR 設定（版 1.2, P7） ----

#[test]
fn プロジェクトのasr設定は保存して開くと戻り_不正なら拒否する() {
    let dir = dir("asr-settings");
    let target = dir.join("p.vdoc");
    let mut snap = snapshot(None);
    snap.settings = vdoc::ProjectSettings {
        english: Some(true),
        normalize: None,
        dictionaries: vec![vdoc::DictionaryRef {
            id: "abcdefgh12345678".into(),
            name: "医療".into(),
        }],
        speakers: Some(false),
        known_speakers: Some(vec![vdoc::DictionaryRef {
            id: "spk_a".into(),
            name: "山田".into(),
        }]),
        recognition_mode: Some("separate".into()),
    };
    save(&target, &snap).unwrap();
    let opened = open(&target).unwrap();
    assert_eq!(opened.settings, snap.settings);
    let list = entries(&target);
    assert_eq!(
        json(&list, "project.json")["asrSettings"],
        serde_json::json!({
            "english": true,
            "dictionaries": [{"id": "abcdefgh12345678", "name": "医療"}],
            "speakers": false,
            "knownSpeakers": [{"id": "spk_a", "name": "山田"}],
            "recognitionMode": "separate"
        })
    );
    // 上書きが無ければ項目ごと書かない（版 1.1 のファイルは既定の設定で開く）。
    let (_, plain) = saved("asr-settings-none");
    let opened = open(&plain).unwrap();
    assert_eq!(opened.settings, vdoc::ProjectSettings::default());
    assert!(
        json(&entries(&plain), "project.json")
            .get("asrSettings")
            .is_none()
    );

    let edit = |name: &str, settings: Value| {
        tampered(name, |list| {
            let mut project = json(list, "project.json");
            project["asrSettings"] = settings;
            set_json(list, "project.json", &project);
            fix_manifest(list);
        })
    };
    let same = serde_json::json!({"id": "a", "name": "x"});
    for (name, settings) in [
        (
            "asr-dup",
            serde_json::json!({"dictionaries": [same.clone(), same]}),
        ),
        (
            "asr-ctrl",
            serde_json::json!({"dictionaries": [{"id": "a\n", "name": "x"}]}),
        ),
        ("asr-type", serde_json::json!({"english": "yes"})),
        (
            "asr-known-dup",
            serde_json::json!({"knownSpeakers": [{"id": "a", "name": "x"}, {"id": "a", "name": "y"}]}),
        ),
    ] {
        assert_eq!(
            edit(name, settings).map(|_| ()),
            Err(VdocErrorKind::Schema),
            "{name}"
        );
    }
}

#[test]
fn asr_applied_cursor_is_persisted_with_the_project_snapshot() {
    let dir = dir("asr-applied-cursor");
    let target = dir.join("project.vdoc");
    let journal_id = "0123456789abcdef0123456789abcdef";

    let mut first_snapshot = snapshot(None);
    assert!(
        first_snapshot
            .preserved
            .advance_applied_event_cursor(journal_id, 1)
            .unwrap()
    );
    assert!(
        first_snapshot
            .preserved
            .advance_applied_event_cursor(journal_id, 2)
            .unwrap()
    );
    save(&target, &first_snapshot).unwrap();

    let opened = open(&target).unwrap();
    assert_eq!(
        opened.preserved.applied_event_sequence(journal_id).unwrap(),
        2
    );

    // Re-saving the opened project preserves the opaque project metadata as well.
    let mut next = snapshot(None);
    next.preserved = opened.preserved.clone();
    next.expected = Some(opened.stamp);
    next.revision = RevisionPlan {
        note: None,
        history: opened.history.clone(),
        parent: opened.history.current,
        new_id: revision_id(1),
    };
    save(&target, &next).unwrap();
    let reopened = open(&target).unwrap();
    assert_eq!(
        reopened
            .preserved
            .applied_event_sequence(journal_id)
            .unwrap(),
        2
    );
}

#[test]
fn 変更履歴を保存して開き直しても残り_つながりを検証できる() {
    let dir = dir("changes");
    let path = dir.join("changes.vdoc");
    let mut snap = snapshot(None);
    snap.changes.append(
        "2026-12-19T00:00:00Z".into(),
        "佐藤".into(),
        "本文編集".into(),
        vec![vdoc::SegmentChangeRecord {
            segment_id: "s000000000000001".into(),
            before: Some("a".into()),
            after: Some("b".into()),
        }],
    );
    vdoc::save(&path, &snap).unwrap();
    let opened = vdoc::open(&path).unwrap();
    assert_eq!(opened.changes, snap.changes);
    assert!(opened.changes.verify());
    assert!(
        opened
            .manifest
            .entry("history/changes.json")
            .is_some_and(|e| !e.required)
    );

    // 履歴が無ければエントリを書かず、開くと空
    let empty = dir.join("empty.vdoc");
    vdoc::save(&empty, &snapshot(None)).unwrap();
    let opened = vdoc::open(&empty).unwrap();
    assert!(opened.changes.is_empty());
    assert!(opened.manifest.entry("history/changes.json").is_none());
}

#[test]
fn 段落の始まりの無い古い文書も範囲外の印も本文はそのまま開く() {
    let starts = |value: Option<serde_json::Value>| {
        let opened = tampered("paragraphs", |list| {
            let mut t = json(list, "transcript/transcript.json");
            let segment = t["segments"][1].as_object_mut().unwrap();
            match value {
                Some(value) => segment.insert("paragraphStarts".into(), value),
                None => segment.remove("paragraphStarts"),
            };
            set_json(list, "transcript/transcript.json", &t);
            fix_manifest(list);
        })
        .unwrap();
        let segment = &opened.document.segments()[1];
        assert_eq!(segment.text(), "こんにちは");
        assert!(segment.marks().paragraph);
        segment.paragraph_starts()
    };
    assert_eq!(starts(None), [] as [usize; 0]);
    assert_eq!(starts(Some(serde_json::json!([0, 3, 5, 99]))), [3]);
}

/// 読み込みのどの段階で要らなくなっても、そこでやめる（展開・JSON の解析・発話や系譜の変換）。
#[test]
fn 開くのをどの確認点でもやめられる() {
    use std::cell::Cell;
    use std::rc::Rc;
    use vdoc::progress::{ProgressStage, cancel_when, watch};

    let (dir, path) = saved("cancel-open");
    // `stop` 回目の確認からやめる。開けたかと、確認した回数を返す。
    let open = |stop: usize| {
        let checks = Rc::new(Cell::new(0));
        let seen = Rc::clone(&checks);
        let opened = watch(
            ProgressStage::Reading,
            |_| {},
            || {
                cancel_when(move || {
                    seen.set(seen.get() + 1);
                    seen.get() >= stop
                });
                vdoc::open(&path).is_ok()
            },
        );
        (opened, checks.get())
    };
    let (opened, checks) = open(usize::MAX);
    assert!(opened);
    let document = document();
    assert!(checks > document.segments().len() + document.chunks().len());
    for stop in 1..=checks {
        assert!(!open(stop).0, "{stop}/{checks}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// 数の項目を 1 つずつ極端な値にする。どれも異常終了せず、開くか、理由を付けて断る。
/// 開いたものは、もう一度保存しても異常終了しない（範囲の計算があふれない）。
#[test]
fn 数の項目が極端でも異常終了しない() {
    fn numbers(value: &Value, at: &str, found: &mut Vec<String>) {
        match value {
            Value::Number(_) => found.push(at.to_owned()),
            Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    numbers(item, &format!("{at}/{i}"), found);
                }
            }
            Value::Object(fields) => {
                for (key, item) in fields {
                    numbers(item, &format!("{at}/{key}"), found);
                }
            }
            _ => {}
        }
    }
    let (dir, target) = saved("extreme");
    let list = entries(&target);
    let extremes = [
        serde_json::json!(0),
        serde_json::json!(-1),
        serde_json::json!(u32::MAX),
        serde_json::json!(i64::MAX),
        serde_json::json!(u64::MAX - 1),
        serde_json::json!(u64::MAX),
        serde_json::json!(1.5e300),
    ];
    let (mut tried, mut opened, mut resaved) = (0, 0, 0);
    for (name, _, _) in list
        .iter()
        .filter(|(n, _, _)| Path::new(n).extension().is_some_and(|e| e == "json"))
    {
        let original = json(&list, name);
        let mut places = Vec::new();
        numbers(&original, "", &mut places);
        for place in places {
            for extreme in &extremes {
                let mut changed: Entries = list.clone();
                let mut file = original.clone();
                *file.pointer_mut(&place).unwrap() = extreme.clone();
                set_json(&mut changed, name, &file);
                if name != "manifest.json" {
                    fix_manifest(&mut changed);
                }
                let path = dir.join("extreme.vdoc");
                write_entries(&path, &changed);
                tried += 1;
                let Ok(project) = open(&path) else { continue };
                opened += 1;
                // 画面へ渡せる大きさ（2^53 未満）の時刻・番号だけを受け入れる。
                let doc = &project.document;
                let positions = doc
                    .chunks()
                    .iter()
                    .map(|c| c.range.end().0)
                    .chain(doc.segments().iter().map(|s| s.range().end().0))
                    .chain(doc.segments().iter().flat_map(|s| {
                        let times = s.chars().iter().filter_map(|c| c.alignment);
                        times.map(|t| t.end.unwrap_or(t.start).0)
                    }))
                    .chain(project.history.revisions.iter().map(|r| r.generation));
                assert!(
                    positions.max().unwrap() < 1 << 53,
                    "{name}{place} = {extreme}"
                );
                let mut again = snapshot(None);
                again.document = project.document.clone();
                again.speakers = project.speakers.clone();
                again.revision.history = project.history.clone();
                again.revision.new_id = revision_id(9);
                // 保存できたものは、必ず同じ文書として開き直せる。
                let copy = dir.join("again.vdoc");
                if save(&copy, &again).is_ok() {
                    let reopened = open(&copy).unwrap_or_else(|e| {
                        panic!("{name}{place} = {extreme}: 開き直せない: {}", e.message)
                    });
                    assert_eq!(reopened.document.chunks(), doc.chunks());
                    assert_eq!(reopened.document.segments(), doc.segments());
                    resaved += 1;
                }
            }
        }
    }
    assert!(
        tried > 200 && opened > 0 && resaved > 0,
        "{tried} 件・{opened} 件・{resaved} 件"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// 取り込んだばかりのファイル `name`（音声の読み取りの試験と同じもの）。
fn imported(name: &str) -> (AudioSource, AudioPayload) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../audio/tests/fixtures")
        .join(name);
    let reader = audio::open_audio(&path).unwrap();
    let source = AudioSource::file(path);
    let payload = AudioPayload::Imported {
        source: source.clone(),
        extension: source.extension().unwrap().into(),
        sample_rate: reader.sample_rate(),
        channels: reader.channels(),
        frames: reader.frames(),
        original_name: Some(name.into()),
    };
    (source, payload)
}

fn save_audio(dir: &Path, name: &str, payload: AudioPayload) -> (PathBuf, vdoc::AudioEntry) {
    let target = dir.join(format!("{name}.vdoc"));
    let hertz = match &payload {
        AudioPayload::Imported { sample_rate, .. } | AudioPayload::Original { sample_rate, .. } => {
            *sample_rate
        }
        _ => RATE,
    };
    let mut snap = snapshot(Some(payload));
    snap.document = TranscriptDocument::empty(domain::SampleRate::new(hertz).unwrap());
    save(&target, &snap).unwrap();
    let entry = open(&target).unwrap().audio.unwrap();
    (target, entry)
}

#[test]
fn 動画を取り込んだ文書には音声だけが入る() {
    let dir = dir("video");
    for (name, extension) in [
        ("video.mp4", "m4a"),
        ("video.mkv", "m4a"),
        ("video-vorbis.webm", "flac"),
    ] {
        let (source, payload) = imported(name);
        let before = std::fs::read(&source.path).unwrap();
        let (target, entry) = save_audio(&dir, name, payload);
        assert_eq!(entry.meta.entry, format!("audio/original.{extension}"));
        assert_eq!(entry.meta.original_name.as_deref(), Some(name));
        assert!(entry.slice.len * 3 < before.len() as u64 * 2, "{name}");
        assert_eq!(
            std::fs::read(&source.path).unwrap(),
            before,
            "元の動画はそのまま"
        );

        let mut video = audio::open_source(&source).unwrap();
        let mut kept = audio::open_source(&entry.source(&target)).unwrap();
        assert_eq!(kept.frames(), video.frames());
        assert_eq!(entry.meta.frames, video.frames());
        let (a, b) = (
            audio::read_all(video.as_mut()).unwrap(),
            audio::read_all(kept.as_mut()).unwrap(),
        );
        assert!(
            a.iter()
                .zip(&b)
                .all(|(a, b)| (a - b).abs() <= 1.0 / 32_768.0)
        );
    }
    // 作業用のファイルは残らない。
    let left = std::fs::read_dir(&dir).unwrap().count();
    assert_eq!(left, 3);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn 音声だけのファイルと保存済みの動画はバイト列のまま残す() {
    let dir = dir("video-kept");
    let (source, payload) = imported("tone.m4a");
    let (_, entry) = save_audio(&dir, "tone", payload);
    let sha = |source: &AudioSource| hex(&Sha256::digest(std::fs::read(&source.path).unwrap()));
    assert_eq!(entry.sha256, sha(&source));

    // 前の版が保存した、動画が丸ごと入った文書。
    let (source, payload) = imported("video.mp4");
    let AudioPayload::Imported {
        source: video,
        extension,
        sample_rate,
        channels,
        frames,
        original_name,
    } = payload
    else {
        unreachable!()
    };
    let old = AudioPayload::Original {
        source: video,
        extension,
        sample_rate,
        channels,
        frames,
        original_name,
    };
    let (_, entry) = save_audio(&dir, "old", old);
    assert_eq!(entry.meta.entry, "audio/original.mp4");
    assert_eq!(entry.sha256, sha(&source));
    std::fs::remove_dir_all(dir).unwrap();
}
