use std::fmt;
use std::ops::Deref;

use indexmap::IndexSet;
use jskit::regex::RegexExt;
use jskit::{Error, re, text};
use serde::{Deserialize, Serialize};
use shared_base::error_message;
use url::Url;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WtError {
    pub message: String,
    pub hint: Option<String>,
    pub exit_code: i32,
}

impl WtError {
    pub fn new(message: impl Into<String>, hint: Option<&str>) -> Self {
        Self::with_exit_code(message, hint, 1)
    }

    pub fn with_exit_code(message: impl Into<String>, hint: Option<&str>, exit_code: i32) -> Self {
        WtError { message: message.into(), hint: hint.map(str::to_owned), exit_code }
    }
}

impl fmt::Display for WtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for WtError {}

macro_rules! kinds {
    ($($name:ident = $code:literal),+ $(,)?) => {$(
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct $name(WtError);

        impl $name {
            pub fn new(message: impl Into<String>, hint: Option<&str>) -> Self {
                $name(WtError::with_exit_code(message, hint, $code))
            }
        }

        wraps!($name, |error| &error.0);
    )+};
}

macro_rules! wraps {
    ($name:ident, |$error:ident| $base:expr) => {
        impl Deref for $name {
            type Target = WtError;

            fn deref(&self) -> &WtError {
                let $error = self;
                $base
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.message)
            }
        }

        impl std::error::Error for $name {}
    };
}

kinds! { UsageError = 2, AuthError = 3, AppUnavailableError = 4 }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DryRunAbort(WtError);

impl DryRunAbort {
    pub fn new(message: impl Into<String>) -> Self {
        DryRunAbort(WtError::with_exit_code(message, None, 0))
    }
}

wraps!(DryRunAbort, |error| &error.0);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApiErrorArgs {
    pub service: String,
    pub status: u16,
    pub url: String,
    pub body: String,
    pub hint: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiError {
    base: WtError,
    pub service: String,
    pub status: u16,
    pub url: String,
    pub body: String,
}

impl ApiError {
    pub fn new(args: ApiErrorArgs) -> Self {
        let ApiErrorArgs { service, status, url, body, hint } = args;
        let preview = if text::len(&body) > 600 { format!("{}…", text::slice(&body, 0, 600)) } else { body.clone() };
        let message = format!("{service} API {status} — {}\n{preview}", redact_url(&url));
        let hint = hint.or_else(|| hint_for_status(&service, status));
        let exit_code = if matches!(status, 401 | 403) { 3 } else { 1 };
        ApiError { base: WtError { message, hint, exit_code }, service, status, url, body }
    }
}

wraps!(ApiError, |error| &error.base);

fn hint_for_status(service: &str, status: u16) -> Option<String> {
    match status {
        401 => Some(format!("{service} 자격증명이 없거나 만료되었습니다. `soguem auth login {}`로 다시 등록하세요.", service.to_lowercase())),
        403 => Some(format!("{service} 토큰에 권한/스코프가 부족합니다. `soguem doctor`로 현재 토큰이 가진 접근 범위를 확인하세요.")),
        404 => Some("대상이 없거나 토큰 소유자에게 보이지 않습니다. 키/ID와 접근 권한을 확인하세요.".to_owned()),
        429 => Some("레이트 리밋에 걸렸습니다. --limit을 줄이거나 잠시 후 재시도하세요(자동 재시도는 이미 소진).".to_owned()),
        status if status >= 500 => Some("원격 서비스 장애입니다. 잠시 후 재시도하세요.".to_owned()),
        _ => None,
    }
}

pub fn wt_error_of(error: &Error) -> Option<&WtError> {
    error
        .downcast_ref::<WtError>()
        .or_else(|| error.downcast_ref::<UsageError>().map(Deref::deref))
        .or_else(|| error.downcast_ref::<AuthError>().map(Deref::deref))
        .or_else(|| error.downcast_ref::<AppUnavailableError>().map(Deref::deref))
        .or_else(|| error.downcast_ref::<DryRunAbort>().map(Deref::deref))
        .or_else(|| error.downcast_ref::<ApiError>().map(Deref::deref))
}

pub fn redact_url(url: &str) -> String {
    let Ok(mut parsed) = Url::parse(url) else { return url.to_owned() };
    let pairs: Vec<(String, String)> = parsed.query_pairs().into_owned().collect();
    let secret = |key: &str| re!("(?i)token|key|secret|password|auth").test(key);
    if pairs.iter().any(|(key, _)| secret(key)) {
        let mut hidden = IndexSet::new();
        let mut query = parsed.query_pairs_mut();
        query.clear();
        for (key, value) in &pairs {
            if !secret(key) {
                query.append_pair(key, value);
            } else if hidden.insert(key) {
                query.append_pair(key, "«redacted»");
            }
        }
    }
    parsed.to_string()
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliFailure {
    #[serde(default)]
    pub ok: bool,
    pub error: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dry_run: Option<bool>,
}

pub fn cli_failure(error: &Error) -> CliFailure {
    if let Some(error) = error.downcast_ref::<DryRunAbort>() {
        return CliFailure { error: error.message.clone(), exit_code: Some(0), dry_run: Some(true), ..Default::default() };
    }
    match wt_error_of(error) {
        Some(error) => CliFailure { error: error.message.clone(), hint: error.hint.clone(), exit_code: Some(error.exit_code), ..Default::default() },
        None => CliFailure { error: error_message(error), ..Default::default() },
    }
}

pub fn cli_error(failure: &CliFailure) -> Error {
    let message = failure.error.as_str();
    let hint = failure.hint.as_deref();
    if failure.dry_run == Some(true) {
        return DryRunAbort::new(message).into();
    }
    match failure.exit_code {
        Some(2) => UsageError::new(message, hint).into(),
        Some(3) => AuthError::new(message, hint).into(),
        Some(4) => AppUnavailableError::new(message, hint).into(),
        code => WtError::with_exit_code(message, hint, code.unwrap_or(1)).into(),
    }
}
