use luma_domain::{DomainError, ErrorCode};
use serde::{Deserialize, Serialize};
use specta::Type;

/// 稳定的错误契约：`message` 面向用户，不含路径、凭据、SQL 或原始外部错误文本。
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
    pub correlation_id: String,
}

impl AppError {
    pub fn from_domain(err: DomainError, correlation_id: impl Into<String>) -> Self {
        Self {
            code: err.code(),
            message: err.user_message(),
            retryable: err.retryable(),
            correlation_id: correlation_id.into(),
        }
    }

    pub fn internal(correlation_id: impl Into<String>) -> Self {
        Self {
            code: ErrorCode::Internal,
            message: "内部错误，请查看诊断日志。".into(),
            retryable: false,
            correlation_id: correlation_id.into(),
        }
    }

    pub fn invalid(message: impl Into<String>, correlation_id: impl Into<String>) -> Self {
        Self {
            code: ErrorCode::InvalidArgument,
            message: message.into(),
            retryable: false,
            correlation_id: correlation_id.into(),
        }
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for AppError {}

pub type AppResult<T> = Result<T, AppError>;
