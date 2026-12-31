use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    TapUnavailable(i32),
    AggregateUnavailable(i32),
    IoProcUnavailable(i32),
    StartFailed(i32),
    FormatUnavailable,
    NotAttached,
    Unreadable(Vec<String>),
    ExportUnavailable,
    ModelMissing(String),
    Recognizer(String),
    Cocoa(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TapUnavailable(status) => write!(f, "시스템 오디오 탭을 만들지 못했습니다 (OSStatus {status})"),
            Self::AggregateUnavailable(status) => write!(f, "시스템 오디오 장치를 만들지 못했습니다 (OSStatus {status})"),
            Self::IoProcUnavailable(status) => write!(f, "시스템 오디오 콜백을 걸지 못했습니다 (OSStatus {status})"),
            Self::StartFailed(status) => write!(f, "시스템 오디오 캡처를 시작하지 못했습니다 (OSStatus {status})"),
            Self::FormatUnavailable => f.write_str("시스템 오디오 포맷을 읽지 못했습니다"),
            Self::NotAttached => f.write_str("시스템 오디오 탭이 장치에 붙지 않았습니다 — 상대 목소리가 빠집니다"),
            Self::Unreadable(files) => write!(f, "오디오 트랙을 읽을 수 없습니다: {}", files.join(", ")),
            Self::ExportUnavailable => f.write_str("오디오 합성 세션을 만들 수 없습니다"),
            Self::ModelMissing(path) => write!(f, "전사 모델이 없습니다: {path}"),
            Self::Recognizer(reason) => write!(f, "전사 모델을 쓰지 못했습니다: {reason}"),
            Self::Cocoa(description) => f.write_str(description),
        }
    }
}

impl std::error::Error for Failure {}
