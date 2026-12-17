//! 波形の表示用データ（P6, 基本仕様 16.23.2・16.27）。

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use app_core::{AudioTrack, Core, CoreHandle, EngineAvailability, FileLoader, Services};
use contract::{
    Command, CommandResult, CoreEvent, RejectCode, SamplePos, StreamEvent, WaveformState,
};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

const RATE: u32 = 16_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("app-core-waveform-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// ステレオ 16 bit の WAV（左は前半だけ、右は後半だけ鳴る）。
fn write_stereo_wav(path: &Path, frames: u32) {
    let data_len = frames * 4;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * 4).to_le_bytes());
    bytes.extend_from_slice(&4u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        let loud: i16 = if i % 2 == 0 { 16_000 } else { -16_000 };
        let (l, r) = if i < frames / 2 { (loud, 0) } else { (0, loud) };
        bytes.extend_from_slice(&l.to_le_bytes());
        bytes.extend_from_slice(&r.to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

fn empty_core() -> Core {
    Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    )
}

fn reject_code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Rejected { code, .. } => Some(*code),
        CommandResult::Accepted => None,
    }
}

#[test]
fn 音声が替わると世代を進めて作り直し古い結果は捨てる() {
    let dir = dir("core");
    let wav = dir.join("a.wav");
    write_stereo_wav(&wav, RATE * 2);
    let mut core = empty_core();
    assert!(core.waveform_job().is_none());
    core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    assert!(
        core.waveform_job().is_none(),
        "画面が問い合わせるまでは作らない"
    );
    assert_eq!(
        reject_code(
            &core
                .request_waveform(1, SamplePos(0), SamplePos(10), 4, false)
                .unwrap_err()
        ),
        Some(RejectCode::FeatureUnavailable)
    );
    let job = core.waveform_job().unwrap();
    assert!(core.waveform_job().is_none(), "同じ世代は 1 回だけ頼む");

    // 別の音声に替わった後に届いた前の結果は使わない。
    core.new_project(true);
    core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    let next = core.waveform_job().unwrap();
    assert!(next.epoch > job.epoch);
    let mut reader = audio::open_source(&job.source).unwrap();
    let index = audio::PeakIndex::build(
        reader.as_mut(),
        &std::sync::atomic::AtomicBool::new(false),
        |_| {},
    )
    .unwrap()
    .unwrap();
    core.waveform_finished(job.epoch, Ok(index.clone()));
    assert!(
        core.request_waveform(1, SamplePos(0), SamplePos(10), 4, false)
            .is_err()
    );
    core.waveform_finished(next.epoch, Ok(index));
    let StreamEvent::WaveformPeaks { lanes, .. } = core
        .request_waveform(7, SamplePos(0), SamplePos(u64::from(RATE) * 2), 4, true)
        .unwrap()
    else {
        panic!("ピーク");
    };
    assert_eq!(lanes.len(), 2);
    // 左は前半だけ、右は後半だけ。
    assert!(lanes[0].max[0] > 0.4 && lanes[0].max[3] == 0.0);
    assert!(lanes[1].max[0] == 0.0 && lanes[1].max[3] > 0.4);
    assert_eq!(
        reject_code(
            &core
                .request_waveform(1, SamplePos(10), SamplePos(10), 4, false)
                .unwrap_err()
        ),
        Some(RejectCode::NoValidTime)
    );
    // 閉じると波形も無くなる。
    core.new_project(true);
    assert!(core.waveform_job().is_none());
}

fn wait_for(rx: &Receiver<CoreEvent>, pred: impl Fn(&CoreEvent) -> bool) -> CoreEvent {
    loop {
        let event = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("イベントが届きません");
        if pred(&event) {
            return event;
        }
    }
}

#[test]
fn アクターで取り込むと波形を作り_問い合わせにストリームで答え_キャッシュを残す() {
    let dir = dir("actor");
    let data = dir.join("data");
    let wav = dir.join("a.wav");
    write_stereo_wav(&wav, RATE * 3);
    let handle = CoreHandle::spawn(empty_core());
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let (stx, srx) = mpsc::channel();
    handle.subscribe_stream(Box::new(move |e| stx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            loader: Some(std::sync::Arc::new(FileLoader)),
            data_dir: Some(data.clone()),
            ..Services::default()
        },
        EngineAvailability::Unavailable("試験".into()),
    );
    assert_eq!(
        handle.execute(Command::ImportAudio {
            path: wav.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    // 問い合わせるまでは作らない。最初の問い合わせは断られ、作成が始まる。
    let first = handle.execute(Command::RequestWaveform {
        request_id: 1,
        from: SamplePos(0),
        to: SamplePos(10),
        buckets: 4,
        per_channel: false,
    });
    assert_eq!(reject_code(&first), Some(RejectCode::FeatureUnavailable));
    let CoreEvent::WaveformChanged { waveform } = wait_for(
        &rx,
        |e| matches!(e, CoreEvent::WaveformChanged { waveform } if waveform.state == WaveformState::Ready),
    ) else {
        unreachable!()
    };
    assert_eq!(
        (waveform.channels, waveform.frames.0),
        (2, u64::from(RATE) * 3)
    );
    assert_eq!(
        handle.execute(Command::RequestWaveform {
            request_id: 42,
            from: SamplePos(0),
            to: SamplePos(u64::from(RATE) * 3),
            buckets: 100,
            per_channel: false,
        }),
        CommandResult::Accepted
    );
    let peaks = loop {
        if let StreamEvent::WaveformPeaks {
            request_id: 42,
            lanes,
            ..
        } = srx.recv_timeout(Duration::from_secs(10)).unwrap()
        {
            break lanes;
        }
    };
    assert_eq!(peaks.len(), 1);
    assert_eq!(peaks[0].max.len(), 100);
    // 統合波形は前半も後半も鳴っている（チャンネル間で最も外側）。
    assert!(peaks[0].max.iter().all(|m| *m > 0.4));
    assert!(peaks[0].min.iter().all(|m| *m < -0.4));
    let cached: Vec<_> = std::fs::read_dir(data.join("peaks")).unwrap().collect();
    assert_eq!(cached.len(), 1);
}

#[test]
fn 明示的に止めると以後のコマンドを断り_二度止めても待たない() {
    let handle = CoreHandle::spawn(empty_core());
    handle.shutdown();
    handle.shutdown();
    assert_eq!(
        reject_code(&handle.execute(Command::GetDocumentSnapshot)),
        Some(RejectCode::InvariantViolation)
    );
    // Drop でも二重に止めない。
    drop(handle);
}
