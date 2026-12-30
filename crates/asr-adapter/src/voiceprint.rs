//! 声紋ストア（エンジン無し, ライブラリの `docs/VOICEPRINT_DB.md`）。
//!
//! 声紋の正本はライブラリの暗号化声紋ストア（基本仕様 16.37.3）。アプリは 1 人ずつ
//! 登録・名前の変更・使う/使わない・削除を指示するだけで、置き場所・暗号化・
//! 同時に開いた人どうしの整合はライブラリが受け持つ。
//!
//! - 各変更はその場でファイルに書く。書けなかったら変更前のまま。
//! - 書き込みは `<store>.lock` の OS ロックを取って「最新を読み直す → 変更 → 書く」を
//!   1 つで行う。別のプログラム（ベンチアプリ、もう 1 つの本アプリ、エンジン）が同時に
//!   変えても両方残る。他が 10 秒以上書き続けていると [`AsrError::is_busy`] で失敗し、何も書かない。
//! - 開けないファイル（別のユーザー・PC、鍵が無い、改ざん）は空に見え、上書きしない
//!   （[`VoiceprintStore::status`] が `ERR_ACCESS_DENIED`、変更はすべて拒否される）。
//!
//! 呼び出しはロック待ち（最大 10 秒）や話者モデルの読み込み（最初の登録）で止まることがある。
//! UI のスレッドから呼ばない。

use messages::tr;
use std::ffi::{CString, c_char};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::Arc;

use serde::Deserialize;

use crate::error::{AsrError, Result};
use crate::library::{Library, cstring};
use crate::options::option_string;
use crate::sys::{self, Api};

/// 声紋ストアを開く設定。`None` はライブラリの既定値。
///
/// 認識エンジンと同じファイル・同じ話者モデルを指すこと（[`crate::EngineOptions`] の
/// `voiceprint_store` / `user_dir` / `root` と揃える）。別のモデルで登録した声紋は照合できない。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VoiceprintStoreOptions {
    /// ストアのファイル。相対パスは利用者フォルダの下（既定 `voiceprints.oed`）。
    pub store: Option<PathBuf>,
    /// 利用者フォルダ（既定はライブラリの `asr_user_dir`）。
    pub user_dir: Option<PathBuf>,
    /// モデル配置のルート（登録に使う話者モデルを探す）。
    pub root: Option<PathBuf>,
    /// 上記以外の項目（`voiceprint_key_file` など）。
    pub extra: Vec<(String, String)>,
}

impl VoiceprintStoreOptions {
    pub fn to_options_string(&self) -> Result<String> {
        let mut pairs: Vec<(String, String)> = Vec::new();
        for (key, path) in [
            ("voiceprint_store", &self.store),
            ("user_dir", &self.user_dir),
            ("root", &self.root),
        ] {
            if let Some(path) = path {
                pairs.push((key.into(), path.to_string_lossy().into_owned()));
            }
        }
        pairs.extend(self.extra.iter().cloned());
        option_string(&pairs)
    }
}

/// 登録された 1 人。
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceprintProfile {
    pub id: String,
    pub name: String,
    /// 声紋のサンプル数（3 秒ごとに 1 つ）。
    pub samples: u32,
    pub seconds: f64,
    /// 識別に使うか。
    pub active: bool,
}

/// サンプル 1 つ（[`VoiceprintStore::get`]）。
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceprintSample {
    pub id: String,
    pub source: String,
    pub seconds: f64,
    /// `active` / `pending` / `excluded` / `negative`。
    pub state: String,
}

/// 1 人の詳細。
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceprintDetail {
    pub profile: VoiceprintProfile,
    pub samples: Vec<VoiceprintSample>,
}

/// 開いた声紋ストア。別スレッドへ移せるが、同時に複数スレッドからは使えない。
pub struct VoiceprintStore {
    api: Arc<Api>,
    raw: *mut sys::AsrVoiceprintDb,
}

// SAFETY: ハンドルは特定のスレッドに結び付いていない（ライブラリはロックとファイルで整合を取る）。
// `&mut self` で使うので同時呼び出しは起きない（`Sync` にはしない）。
unsafe impl Send for VoiceprintStore {}

impl std::fmt::Debug for VoiceprintStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceprintStore").finish_non_exhaustive()
    }
}

impl Library {
    /// 声紋ストアを開く。ファイルが無ければ最初の登録で作る。
    ///
    /// 開けないファイルでも開くこと自体は成功する（[`VoiceprintStore::status`] で分かる）。
    pub fn open_voiceprint_store(
        &self,
        options: &VoiceprintStoreOptions,
    ) -> Result<VoiceprintStore> {
        let text = cstring(&options.to_options_string()?)?;
        // SAFETY: text は有効な文字列。NULL はメモリ不足のときだけ。
        let raw = unsafe { (self.api.asr_voiceprint_db_open)(text.as_ptr()) };
        if raw.is_null() {
            return Err(AsrError::Create(
                tr!("asrVoiceprint.openVoiceprintStore").into(),
            ));
        }
        Ok(VoiceprintStore {
            api: Arc::clone(&self.api),
            raw,
        })
    }
}

impl VoiceprintStore {
    fn error(&self, call: &'static str, rc: i32) -> AsrError {
        // SAFETY: raw は有効。文字列は次の呼び出しまで有効なのでここで写す。
        let message = unsafe { sys::owned((self.api.asr_voiceprint_db_last_error)(self.raw)) };
        // SAFETY: 静的文字列を返す。
        let name = unsafe { sys::owned((self.api.asr_error_name)(rc)) };
        AsrError::Call {
            call,
            code: rc,
            name,
            message,
        }
    }

    fn check(&self, call: &'static str, rc: i32) -> Result<i32> {
        if rc < 0 {
            Err(self.error(call, rc))
        } else {
            Ok(rc)
        }
    }

    fn text(&self, call: &'static str, f: impl FnMut(*mut c_char, i32) -> i32) -> Result<String> {
        sys::read_string_rc(f).map_err(|rc| self.error(call, rc))
    }

    /// 使えるか。開けないファイルなら `ERR_ACCESS_DENIED`（以後の変更はすべて拒否される）。
    pub fn status(&mut self) -> Result<()> {
        // SAFETY: raw は有効。
        let rc = unsafe { (self.api.asr_voiceprint_db_status)(self.raw) };
        self.check("asr_voiceprint_db_status", rc).map(drop)
    }

    /// ファイルの絶対パス。
    pub fn path(&self) -> Result<PathBuf> {
        let (api, raw) = (&self.api, self.raw);
        // SAFETY: raw は有効。
        self.text("asr_voiceprint_db_path", |o, l| unsafe {
            (api.asr_voiceprint_db_path)(raw, o, l)
        })
        .map(PathBuf::from)
    }

    /// ファイルを読み直す（他の変更は各呼び出しの前に自動で読むので、通常は不要）。
    pub fn reload(&mut self) -> Result<()> {
        // SAFETY: raw は有効。
        let rc = unsafe { (self.api.asr_voiceprint_db_reload)(self.raw) };
        self.check("asr_voiceprint_db_reload", rc).map(drop)
    }

    /// 登録されている人の一覧。
    pub fn list(&mut self) -> Result<Vec<VoiceprintProfile>> {
        let (api, raw) = (&self.api, self.raw);
        // SAFETY: raw は有効。
        let text = self.text("asr_voiceprint_db_list", |o, l| unsafe {
            (api.asr_voiceprint_db_list)(raw, o, l)
        })?;
        parse_profiles(&text).map_err(|e| Self::parse_error("asr_voiceprint_db_list", &e))
    }

    /// 1 人の詳細。居なければ `ERR_NOT_FOUND`。
    pub fn get(&mut self, id: &str) -> Result<VoiceprintDetail> {
        let id = cstring(id)?;
        let (api, raw) = (&self.api, self.raw);
        // SAFETY: raw と id は有効。
        let text = self.text("asr_voiceprint_db_get", |o, l| unsafe {
            (api.asr_voiceprint_db_get)(raw, id.as_ptr(), o, l)
        })?;
        parse_detail(&text).map_err(|e| Self::parse_error("asr_voiceprint_db_get", &e))
    }

    /// mono の PCM（何 Hz でもよい）から登録する。同じ `id` なら追加。
    /// 無音を除いて 3 秒ごとに 1 サンプル。戻り値は追加したサンプル数（0 なら足りなかった）。
    pub fn enroll(
        &mut self,
        samples: &[f32],
        sample_rate: u32,
        id: &str,
        name: Option<&str>,
    ) -> Result<usize> {
        let (id, name) = (cstring(id)?, optional(name)?);
        let rate = i32::try_from(sample_rate).map_err(|_| {
            AsrError::InvalidOptions(tr!("asrVoiceprint.enroll", sample_rate = sample_rate))
        })?;
        // SAFETY: samples は len 個の float。文字列は有効か NULL。
        let rc = unsafe {
            (self.api.asr_voiceprint_db_enroll)(
                self.raw,
                samples.as_ptr(),
                samples.len() as i64,
                rate,
                id.as_ptr(),
                name.as_ref().map_or(ptr::null(), |n| n.as_ptr()),
            )
        };
        self.check("asr_voiceprint_db_enroll", rc)
            .map(|n| n as usize)
    }

    /// 音声ファイルから登録する（複数チャンネルは平均）。
    pub fn enroll_file(&mut self, path: &Path, id: &str, name: Option<&str>) -> Result<usize> {
        let (path, id, name) = (
            cstring(&path.to_string_lossy())?,
            cstring(id)?,
            optional(name)?,
        );
        // SAFETY: 文字列は有効か NULL。
        let rc = unsafe {
            (self.api.asr_voiceprint_db_enroll_file)(
                self.raw,
                path.as_ptr(),
                id.as_ptr(),
                name.as_ref().map_or(ptr::null(), |n| n.as_ptr()),
            )
        };
        self.check("asr_voiceprint_db_enroll_file", rc)
            .map(|n| n as usize)
    }

    /// その人を全サンプルごと消す。
    pub fn delete(&mut self, id: &str) -> Result<()> {
        let id = cstring(id)?;
        // SAFETY: raw と id は有効。
        let rc = unsafe { (self.api.asr_voiceprint_db_delete)(self.raw, id.as_ptr()) };
        self.check("asr_voiceprint_db_delete", rc).map(drop)
    }

    /// 1 サンプルだけ消す（最後の 1 つならその人も消える）。
    pub fn remove_sample(&mut self, id: &str, sample: &str) -> Result<()> {
        let (id, sample) = (cstring(id)?, cstring(sample)?);
        // SAFETY: 文字列は有効。
        let rc = unsafe {
            (self.api.asr_voiceprint_db_remove_sample)(self.raw, id.as_ptr(), sample.as_ptr())
        };
        self.check("asr_voiceprint_db_remove_sample", rc).map(drop)
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<()> {
        let (id, name) = (cstring(id)?, cstring(name)?);
        // SAFETY: 文字列は有効。
        let rc =
            unsafe { (self.api.asr_voiceprint_db_rename)(self.raw, id.as_ptr(), name.as_ptr()) };
        self.check("asr_voiceprint_db_rename", rc).map(drop)
    }

    /// 識別に使うか（使わないだけで消さない）。
    pub fn set_active(&mut self, id: &str, active: bool) -> Result<()> {
        let id = cstring(id)?;
        // SAFETY: raw と id は有効。
        let rc = unsafe {
            (self.api.asr_voiceprint_db_set_active)(self.raw, id.as_ptr(), i32::from(active))
        };
        self.check("asr_voiceprint_db_set_active", rc).map(drop)
    }

    fn parse_error(call: &'static str, error: &serde_json::Error) -> AsrError {
        AsrError::Call {
            call,
            code: sys::ERR_FORMAT,
            name: None,
            message: Some(tr!("asrVoiceprint.str", error = error)),
        }
    }
}

impl Drop for VoiceprintStore {
    fn drop(&mut self) {
        // SAFETY: raw は有効で、以後使わない。
        unsafe { (self.api.asr_voiceprint_db_close)(self.raw) };
    }
}

fn optional(text: Option<&str>) -> Result<Option<CString>> {
    text.filter(|t| !t.is_empty()).map(cstring).transpose()
}

/// ライブラリが返す 1 人（ヘッダーの `asr_voiceprint_db_list`）。知らない項目は無視する。
///
/// 足りない・型の違う値は、それらしい値（0・空・使う）で補わずエラーにする。補うと、ライブラリの版が
/// 合わないときに、使わない設定の人を識別に使っているように見せてしまう。
#[derive(Deserialize)]
struct ProfileJson {
    id: String,
    name: String,
    samples: u32,
    seconds: f64,
    status: StatusJson,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum StatusJson {
    Active,
    Inactive,
}

#[derive(Deserialize)]
struct SampleJson {
    id: String,
    source: String,
    seconds: f64,
    state: String,
}

#[derive(Deserialize)]
struct DetailJson {
    #[serde(flatten)]
    profile: ProfileJson,
    sample_list: Vec<SampleJson>,
}

fn invalid(message: &str) -> serde_json::Error {
    serde::de::Error::custom(message)
}

fn checked_seconds(seconds: f64) -> serde_json::Result<f64> {
    if seconds.is_finite() && seconds >= 0.0 {
        Ok(seconds)
    } else {
        Err(invalid(tr!("asrVoiceprint.checkedSeconds")))
    }
}

fn profile(json: ProfileJson) -> serde_json::Result<VoiceprintProfile> {
    if json.id.is_empty() {
        return Err(invalid(tr!("asrVoiceprint.profile")));
    }
    Ok(VoiceprintProfile {
        id: json.id,
        name: json.name,
        samples: json.samples,
        seconds: checked_seconds(json.seconds)?,
        active: matches!(json.status, StatusJson::Active),
    })
}

fn parse_profiles(text: &str) -> serde_json::Result<Vec<VoiceprintProfile>> {
    serde_json::from_str::<Vec<ProfileJson>>(text)?
        .into_iter()
        .map(profile)
        .collect()
}

fn parse_detail(text: &str) -> serde_json::Result<VoiceprintDetail> {
    let detail: DetailJson = serde_json::from_str(text)?;
    Ok(VoiceprintDetail {
        profile: profile(detail.profile)?,
        samples: detail
            .sample_list
            .into_iter()
            .map(|s| {
                Ok(VoiceprintSample {
                    id: s.id,
                    source: s.source,
                    seconds: checked_seconds(s.seconds)?,
                    state: s.state,
                })
            })
            .collect::<serde_json::Result<_>>()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_name_the_same_store_as_the_engine() {
        let options = VoiceprintStoreOptions {
            store: Some("voiceprints.oed".into()),
            user_dir: Some("/data/user".into()),
            root: Some("/opt/asr".into()),
            extra: vec![("voiceprint_key_file".into(), "k.bin".into())],
        };
        assert_eq!(
            options.to_options_string().unwrap(),
            "voiceprint_store=voiceprints.oed;user_dir=/data/user;root=/opt/asr;\
             voiceprint_key_file=k.bin"
        );
        let bad = VoiceprintStoreOptions {
            store: Some("a;b".into()),
            ..VoiceprintStoreOptions::default()
        };
        assert!(bad.to_options_string().is_err());
    }

    const YAMADA: &str =
        r#"{"id":"yamada","name":"山田","samples":3,"seconds":9.5,"status":"inactive"}"#;

    #[test]
    fn profiles_read_the_library_json() {
        assert_eq!(
            parse_profiles(&format!("[{YAMADA}]")).unwrap(),
            [VoiceprintProfile {
                id: "yamada".into(),
                name: "山田".into(),
                samples: 3,
                seconds: 9.5,
                active: false,
            }]
        );
        assert_eq!(parse_profiles("[]").unwrap(), []);
        // 詳細（ライブラリの `ProfileJson`）。知らない項目は無視する。
        let detail = parse_detail(
            r#"{"id":"a","name":"","samples":1,"seconds":3,"status":"active","active":true,
                "sample_list":[{"id":"s1","source":"enroll","condition":"","seconds":3.0,
                "weight":1,"state":"active"}]}"#,
        )
        .unwrap();
        assert!(detail.profile.active);
        assert_eq!(detail.samples.len(), 1);
        assert_eq!(detail.samples[0].state, "active");
    }

    #[test]
    fn broken_profiles_are_errors_not_plausible_values() {
        for (from, to) in [
            (r#""id":"yamada""#, r#""id":"""#),
            (r#""id":"yamada""#, r#""id":7"#),
            (r#""name":"山田","#, ""),
            (r#""samples":3"#, r#""samples":-1"#),
            (r#""samples":3"#, r#""samples":4294967296"#),
            (r#""seconds":9.5"#, r#""seconds":-1.0"#),
            (r#""seconds":9.5"#, r#""seconds":null"#),
            (r#""inactive""#, r#""paused""#),
            (r#","status":"inactive""#, ""),
        ] {
            let text = YAMADA.replace(from, to);
            assert_ne!(text, YAMADA);
            assert!(parse_profiles(&format!("[{text}]")).is_err(), "{text}");
        }
        assert!(parse_profiles("{}").is_err(), "一覧でない");
        assert!(parse_detail(YAMADA).is_err(), "サンプルの一覧が無い");
    }
}
