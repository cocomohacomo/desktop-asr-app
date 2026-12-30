//! エンジン設定。ライブラリのオプション文字列（`k=v;…`）へ変換する。
//!
//! 既定値はライブラリに任せ、指定した項目だけを渡す（実効値は [`crate::Library::options_dump`] で確認する）。

use messages::tr;
use std::fmt::Write as _;
use std::path::PathBuf;

use crate::error::{AsrError, Result};

/// 話者分離の方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiarizationBackend {
    /// 匿名の話者分離（ライブラリ既定）。
    Host,
    /// 声紋による識別を含む。
    Native,
}

/// エンジン生成時の設定。`None` の項目はライブラリの既定値を使う。
///
/// 実行中に変えられるのは Partial 関連（[`PartialCadence`]）だけ。それ以外を変えるには
/// エンジンを作り直す（ライブラリの制約）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EngineOptions {
    /// モデル配置のルート（相対パスの基準）。
    pub root: Option<PathBuf>,
    /// エンコーダのファイル（事前最適化したモデルを使うとき）。
    pub encoder: Option<PathBuf>,
    /// ASR の ONNX Runtime スレッド数（ライブラリ推奨 1〜2）。
    pub num_threads_asr: Option<u32>,
    /// 確定処理の並列度。1 は push 内で確定（呼び出し元スレッドが止まる）。
    pub parallel_workers: Option<u32>,
    /// 確定ワーカーの認識スレッド数（0 = 自動）。
    pub asr_pool_threads: Option<u32>,
    /// `modified_beam_search` で認識する（`asr_beam_search`）。認識中のホットワード差し替え
    /// （`asr_engine_set_hotwords`）が効くのはこの方式のときだけ。
    pub beam_search: Option<bool>,
    /// 話が途切れないとき、この長さ（秒）を超えたら静かな所で区切って確定する（`early_commit_sec`。
    /// 静かな所がなければ 1.5 倍で区切る）。
    pub early_commit_sec: Option<u32>,
    /// 話者分離を有効にする（`AsrConfig.enable_diarization`）。
    pub diarization: bool,
    pub diarization_backend: Option<DiarizationBackend>,
    /// 声紋ストアのファイル（相対パスは利用者フォルダの下。既定 `voiceprints.oed`）。
    /// [`crate::VoiceprintStore`] と同じファイルを指すこと。
    pub voiceprint_store: Option<PathBuf>,
    /// 利用者フォルダ（声紋ストアなどの置き場所）。
    pub user_dir: Option<PathBuf>,
    pub partials: PartialCadence,
    /// LLM 向け文脈イベント（`LLM_CONTEXT`）。
    pub llm_context: Option<bool>,
    /// 文脈補正の提案（`CORRECTION`）。
    pub correction_suggest: Option<bool>,
    /// 正文化（`NORMALIZED`）。
    pub seibunka: Option<bool>,
    /// 用語辞書のファイル（`.json` / `.csv` / `.tsv`。ライブラリの docs/DICTIONARY.md）。
    pub dictionary: Option<PathBuf>,
    /// 主モデル（日本語）のほかに読み込む言語のモデル（言語コードとフォルダ。ライブラリの
    /// docs/MULTILINGUAL.md）。確定ごとに主モデルの自信が低いときだけ使われる。
    pub languages: Vec<(String, PathBuf)>,
    /// 上記以外の項目（ライブラリの CONFIG.md の名前）。
    pub extra: Vec<(String, String)>,
}

/// Partial の出し方。実行中にも変えられる。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PartialCadence {
    pub emit_partials: Option<bool>,
    /// Partial の最短間隔（秒）。
    pub interval_sec: Option<f32>,
    /// Partial のデコードに使ってよい時間の割合。
    pub max_duty: Option<f32>,
}

impl PartialCadence {
    pub fn to_options_string(&self) -> String {
        let mut out = OptionWriter::default();
        self.write(&mut out);
        out.finish()
    }

    fn write(&self, out: &mut OptionWriter) {
        out.opt_bool("emit_partials", self.emit_partials);
        out.opt("partial_interval_sec", self.interval_sec);
        out.opt("partial_max_duty", self.max_duty);
    }
}

/// 続けて話す音声を区切る長さ（秒）。ライブラリの既定は 8。
///
/// 区切るたびに切れ目の語が欠けたり重なったりする。12 にすると切れ目が 3〜4 割減り、続けて話す音声の
/// 誤りが減る（docs/performance.md「続けて話す音声の区切り」）。途切れない話の確定は最大 18 秒後になるが、
/// 途中結果はその間も出る。間のある話はどちらでも同じ所で区切れる。
const EARLY_COMMIT_SEC: u32 = 12;

impl EngineOptions {
    /// ライブ認識の推奨設定（計測の結果。docs/asr-performance-plan.md §12）。
    ///
    /// - 確定はワーカーで行う（`parallel_workers=3`）。1 だと push が確定処理の間（最大約1.3秒）止まる。
    /// - 確定ワーカーの認識スレッドを1本にする（`asr_pool_threads=1`）。自動（コア数/2）より
    ///   CPU 使用量が半分以下で、Final・Partial の遅延はほぼ同じ（ORT のスレッドは待機中もスピンする）。
    /// - ASR スレッドは1本（2本にしても遅延は縮まなかった）。
    pub fn live(root: impl Into<PathBuf>) -> Self {
        Self {
            root: Some(root.into()),
            num_threads_asr: Some(1),
            parallel_workers: Some(3),
            asr_pool_threads: Some(1),
            beam_search: Some(true),
            early_commit_sec: Some(EARLY_COMMIT_SEC),
            partials: PartialCadence {
                emit_partials: Some(true),
                ..PartialCadence::default()
            },
            ..Self::default()
        }
    }

    /// ファイル処理・再認識の推奨設定（Partial なし。出すと CPU が増え、正文化が遅れる）。
    ///
    /// ASR スレッドは 1 本。2026-12-18 の再計測（アプリと同じ 1 秒ずつの供給）で 1・2・3 本の
    /// RTF に差が無く（0.035〜0.040）、確定はワーカー（`asr_pool_threads=1`）が受け持つため。
    /// 録音と同時に動くバッチでは少ないほど録音側の CPU を取らない（docs/asr-performance-plan.md §12.7）。
    pub fn offline(root: impl Into<PathBuf>) -> Self {
        Self {
            root: Some(root.into()),
            num_threads_asr: Some(1),
            parallel_workers: Some(3),
            asr_pool_threads: Some(1),
            beam_search: Some(true),
            early_commit_sec: Some(EARLY_COMMIT_SEC),
            partials: PartialCadence {
                emit_partials: Some(false),
                ..PartialCadence::default()
            },
            ..Self::default()
        }
    }

    /// ライブラリへ渡すオプション文字列。区切り文字を含む値は拒否する。
    pub fn to_options_string(&self) -> Result<String> {
        let mut out = OptionWriter::default();
        if let Some(root) = &self.root {
            out.path("root", root)?;
        }
        if let Some(encoder) = &self.encoder {
            out.path("encoder", encoder)?;
        }
        out.opt("num_threads_asr", self.num_threads_asr);
        out.opt("parallel_workers", self.parallel_workers);
        out.opt("asr_pool_threads", self.asr_pool_threads);
        out.opt_bool("asr_beam_search", self.beam_search);
        out.opt("early_commit_sec", self.early_commit_sec);
        if let Some(backend) = self.diarization_backend {
            out.raw(
                "diarization_backend",
                match backend {
                    DiarizationBackend::Host => "host",
                    DiarizationBackend::Native => "native",
                },
            );
        }
        if let Some(store) = &self.voiceprint_store {
            out.path("voiceprint_store", store)?;
        }
        if let Some(dir) = &self.user_dir {
            out.path("user_dir", dir)?;
        }
        self.partials.write(&mut out);
        out.opt_bool("llm_context", self.llm_context);
        out.opt_bool("correction_suggest", self.correction_suggest);
        out.opt_bool("seibunka", self.seibunka);
        if let Some(dictionary) = &self.dictionary {
            out.path("dictionary", dictionary)?;
        }
        if !self.languages.is_empty() {
            let mut spec = Vec::new();
            for (language, dir) in &self.languages {
                let dir = dir.to_string_lossy();
                for value in [language.as_str(), &dir] {
                    check("asr_languages", value)?;
                    if value.contains(',') {
                        return Err(AsrError::InvalidOptions(tr!(
                            "asrOptions.toOptionsString",
                            value = value
                        )));
                    }
                }
                if language.contains(':') {
                    return Err(AsrError::InvalidOptions(tr!(
                        "asrOptions.toOptionsString2",
                        language = language
                    )));
                }
                spec.push(format!("{language}:{dir}"));
            }
            out.raw("asr_languages", &spec.join(","));
        }
        for (key, value) in &self.extra {
            check(tr!("asrOptions.toOptionsString3"), key)?;
            check(key, value)?;
            out.raw(key, value);
        }
        Ok(out.finish())
    }
}

impl EngineOptions {
    /// このエンジンと同じ声紋ストア・話者モデルを開く設定。
    pub fn voiceprint_store_options(&self) -> crate::VoiceprintStoreOptions {
        crate::VoiceprintStoreOptions {
            store: self.voiceprint_store.clone(),
            user_dir: self.user_dir.clone(),
            root: self.root.clone(),
            extra: Vec::new(),
        }
    }
}

/// `k=v;k=v` の文字列（区切り文字を含む名前・値は拒否する）。
pub(crate) fn option_string(pairs: &[(String, String)]) -> Result<String> {
    let mut out = OptionWriter::default();
    for (key, value) in pairs {
        check(tr!("asrOptions.toOptionsString3"), key)?;
        check(key, value)?;
        out.raw(key, value);
    }
    Ok(out.finish())
}

fn check(what: &str, value: &str) -> Result<()> {
    if value.contains([';', '=', '\0']) {
        Err(AsrError::InvalidOptions(tr!(
            "asrOptions.check",
            what = what,
            value = value
        )))
    } else {
        Ok(())
    }
}

#[derive(Default)]
struct OptionWriter(String);

impl OptionWriter {
    fn raw(&mut self, key: &str, value: &str) {
        if !self.0.is_empty() {
            self.0.push(';');
        }
        let _ = write!(self.0, "{key}={value}");
    }

    fn opt<T: std::fmt::Display>(&mut self, key: &str, value: Option<T>) {
        if let Some(v) = value {
            self.raw(key, &v.to_string());
        }
    }

    fn opt_bool(&mut self, key: &str, value: Option<bool>) {
        self.opt(key, value.map(u8::from));
    }

    fn path(&mut self, key: &str, path: &std::path::Path) -> Result<()> {
        let text = path.to_string_lossy();
        check(key, &text)?;
        self.raw(key, &text);
        Ok(())
    }

    fn finish(self) -> String {
        self.0
    }
}

/// 認識モデル（transducer）のフォルダに足りないファイル（`encoder` / `decoder` / `joiner` の
/// `.onnx` と `tokens.txt`）。ライブラリと同じく、名前がその語で始まる `.onnx` を探す。
pub fn transducer_missing(dir: &std::path::Path) -> Vec<&'static str> {
    let names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    let mut missing = Vec::new();
    for part in ["encoder", "decoder", "joiner"] {
        if !names.iter().any(|n| {
            n.starts_with(part)
                && std::path::Path::new(n)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("onnx"))
        }) {
            missing.push(part);
        }
    }
    if !names.iter().any(|n| n == "tokens.txt") {
        missing.push("tokens.txt");
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_given_options_are_written_in_order() {
        let options = EngineOptions {
            root: Some("/opt/asr".into()),
            parallel_workers: Some(3),
            diarization_backend: Some(DiarizationBackend::Native),
            partials: PartialCadence {
                emit_partials: Some(false),
                interval_sec: Some(0.4),
                max_duty: None,
            },
            llm_context: Some(true),
            voiceprint_store: Some("vp.oed".into()),
            extra: vec![("vad_threshold".into(), "0.4".into())],
            ..EngineOptions::default()
        };
        assert_eq!(
            options.to_options_string().unwrap(),
            "root=/opt/asr;parallel_workers=3;diarization_backend=native;voiceprint_store=vp.oed;\
             emit_partials=0;partial_interval_sec=0.4;llm_context=1;vad_threshold=0.4"
        );
        let store = options.voiceprint_store_options();
        assert_eq!(store.store.as_deref(), Some(std::path::Path::new("vp.oed")));
        assert_eq!(
            store.root.as_deref(),
            Some(std::path::Path::new("/opt/asr"))
        );
    }

    #[test]
    fn dictionary_and_languages() {
        let options = EngineOptions {
            seibunka: Some(false),
            dictionary: Some("/d/terms.json".into()),
            languages: vec![("en".into(), "/m/en".into())],
            ..EngineOptions::default()
        };
        assert_eq!(
            options.to_options_string().unwrap(),
            "seibunka=0;dictionary=/d/terms.json;asr_languages=en:/m/en"
        );
        let options = EngineOptions {
            languages: vec![("en".into(), "/m/a,b".into())],
            ..EngineOptions::default()
        };
        assert!(options.to_options_string().is_err());
    }

    #[test]
    fn missing_transducer_files() {
        let dir = std::env::temp_dir().join(format!("transducer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(
            transducer_missing(&dir),
            vec!["encoder", "decoder", "joiner", "tokens.txt"]
        );
        for name in [
            "encoder-epoch-99-avg-1.int8.onnx",
            "decoder-epoch-99-avg-1.onnx",
            "joiner-epoch-99-avg-1.int8.onnx",
            "tokens.txt",
        ] {
            std::fs::write(dir.join(name), b"").unwrap();
        }
        assert_eq!(transducer_missing(&dir), Vec::<&str>::new());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn default_writes_nothing() {
        assert_eq!(EngineOptions::default().to_options_string().unwrap(), "");
    }

    #[test]
    fn separators_in_values_are_rejected() {
        let options = EngineOptions {
            root: Some("/a;b".into()),
            ..EngineOptions::default()
        };
        assert!(matches!(
            options.to_options_string(),
            Err(AsrError::InvalidOptions(_))
        ));
        let options = EngineOptions {
            extra: vec![("k=".into(), "v".into())],
            ..EngineOptions::default()
        };
        assert!(options.to_options_string().is_err());
    }

    #[test]
    fn presets_use_one_pool_thread_and_worker_finalization() {
        assert_eq!(
            EngineOptions::live("/r").to_options_string().unwrap(),
            "root=/r;num_threads_asr=1;parallel_workers=3;asr_pool_threads=1;asr_beam_search=1;early_commit_sec=12;emit_partials=1"
        );
        assert_eq!(
            EngineOptions::offline("/r").to_options_string().unwrap(),
            "root=/r;num_threads_asr=1;parallel_workers=3;asr_pool_threads=1;asr_beam_search=1;early_commit_sec=12;emit_partials=0"
        );
    }

    #[test]
    fn cadence_string() {
        let cadence = PartialCadence {
            emit_partials: Some(true),
            interval_sec: Some(0.3),
            max_duty: Some(0.2),
        };
        assert_eq!(
            cadence.to_options_string(),
            "emit_partials=1;partial_interval_sec=0.3;partial_max_duty=0.2"
        );
    }
}
