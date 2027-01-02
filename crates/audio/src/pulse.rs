//! Linux の「PC の音」の取得（`PulseAudio` のモニター。`PipeWire` の互換を含む）。
//!
//! cpal で開いた入力は、OS の既定のマイクが替わると OS がつなぎ替え、PC の音のはずがマイクの音に
//! なることがある。つなぎ替えを断る指定が cpal には無いので、ここで直接開く。

use messages::tr;
use std::sync::Arc;

use futures::executor::block_on;
use pulseaudio::{Client, RecordStream, protocol};

use crate::AudioError;
use crate::capture::{Shared, Writer};

/// 開いているモニター。破棄すると止まる。
pub(crate) struct MonitorStream {
    stream: RecordStream,
    /// ストリームより先に接続を切らない。
    _client: Client,
}

pub(crate) struct Opened {
    pub stream: MonitorStream,
    pub consumer: rtrb::Consumer<f32>,
    pub rate: u32,
    pub channels: u16,
}

impl MonitorStream {
    /// まだ音を取れているか（出力や音声サーバーが無くなると取れなくなる）。
    pub fn alive(&self) -> bool {
        block_on(self.stream.timing_info()).is_ok()
    }
}

fn error(e: &impl std::fmt::Display) -> AudioError {
    AudioError::Device(tr!("audioPulse.error", e = e))
}

/// 出力（`PulseAudio` での名前）のモニターを開く。
pub(crate) fn open_monitor(sink: &str, shared: &Arc<Shared>) -> Result<Opened, AudioError> {
    let client = Client::from_env(c"VDoc Studio").map_err(|e| error(&e))?;
    let name = std::ffi::CString::new(format!("{sink}.monitor")).map_err(|e| error(&e))?;
    let source = block_on(client.source_info_by_name(name)).map_err(|e| error(&e))?;
    let rate = source.sample_spec.sample_rate;
    let channels = source.channel_map.num_channels();
    let (mut writer, consumer) = Writer::new(rate, u16::from(channels), shared)?;
    // 20 ms ずつ受け取る。既定は 2 秒ほどまとめて届くことがあり、マイクとそろえられない。
    let fragment = rate / 50 * u32::from(channels) * 4;
    let params = protocol::RecordStreamParams {
        sample_spec: protocol::SampleSpec {
            format: protocol::SampleFormat::Float32Le,
            sample_rate: rate,
            channels,
        },
        channel_map: source.channel_map,
        source_index: Some(source.index),
        buffer_attr: protocol::stream::BufferAttr {
            max_length: fragment,
            fragment_size: fragment,
            ..Default::default()
        },
        flags: protocol::stream::StreamFlags {
            adjust_latency: true,
            no_move: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let sink = move |data: &[u8]| {
        let samples = data
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        writer.write(samples.len(), samples);
    };
    let stream = block_on(client.create_record_stream(params, sink)).map_err(|e| error(&e))?;
    Ok(Opened {
        stream: MonitorStream {
            stream,
            _client: client,
        },
        consumer,
        rate,
        channels: u16::from(channels),
    })
}
