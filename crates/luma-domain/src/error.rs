use serde::{Deserialize, Serialize};

/// 稳定的错误码契约：前端按码分支，不解析消息文本。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    InvalidArgument,
    NotFound,
    Conflict,
    Unauthorized,
    Forbidden,
    RateLimited,
    Timeout,
    Unavailable,
    StorageFailure,
    Internal,
    MediaNotFound,
    MediaUnsupported,
    GpuInitFailed,
    AudioDeviceFailed,
    MpvIpcTimeout,
    MpvCrashed,
    PlaybackConflict,
    JobNotRetryable,
    AiUnavailable,
    AiPolicyBlocked,
    PathRejected,
    UrlRejected,
    DbReadOnly,
    MigrationFailed,
    /// 用户主动取消（例如关闭文件夹选择对话框），不是错误。
    Cancelled,
}

impl ErrorCode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorCode::InvalidArgument => "INVALID_ARGUMENT",
            ErrorCode::NotFound => "NOT_FOUND",
            ErrorCode::Conflict => "CONFLICT",
            ErrorCode::Unauthorized => "UNAUTHORIZED",
            ErrorCode::Forbidden => "FORBIDDEN",
            ErrorCode::RateLimited => "RATE_LIMITED",
            ErrorCode::Timeout => "TIMEOUT",
            ErrorCode::Unavailable => "UNAVAILABLE",
            ErrorCode::StorageFailure => "STORAGE_FAILURE",
            ErrorCode::Internal => "INTERNAL",
            ErrorCode::MediaNotFound => "MEDIA_NOT_FOUND",
            ErrorCode::MediaUnsupported => "MEDIA_UNSUPPORTED",
            ErrorCode::GpuInitFailed => "GPU_INIT_FAILED",
            ErrorCode::AudioDeviceFailed => "AUDIO_DEVICE_FAILED",
            ErrorCode::MpvIpcTimeout => "MPV_IPC_TIMEOUT",
            ErrorCode::MpvCrashed => "MPV_CRASHED",
            ErrorCode::PlaybackConflict => "PLAYBACK_CONFLICT",
            ErrorCode::JobNotRetryable => "JOB_NOT_RETRYABLE",
            ErrorCode::AiUnavailable => "AI_UNAVAILABLE",
            ErrorCode::AiPolicyBlocked => "AI_POLICY_BLOCKED",
            ErrorCode::PathRejected => "PATH_REJECTED",
            ErrorCode::UrlRejected => "URL_REJECTED",
            ErrorCode::DbReadOnly => "DB_READ_ONLY",
            ErrorCode::MigrationFailed => "MIGRATION_FAILED",
            ErrorCode::Cancelled => "CANCELLED",
        }
    }

    pub fn retryable(&self) -> bool {
        matches!(
            self,
            ErrorCode::RateLimited
                | ErrorCode::Timeout
                | ErrorCode::Unavailable
                | ErrorCode::MpvIpcTimeout
                | ErrorCode::MpvCrashed
                | ErrorCode::GpuInitFailed
                | ErrorCode::AudioDeviceFailed
                | ErrorCode::PlaybackConflict
        )
    }
}

/// 领域层错误。`Display` 面向日志（可含细节）；`user_message` 面向界面（不含路径/凭据/SQL）。
#[derive(Debug, Clone, thiserror::Error)]
pub enum DomainError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid argument: {0}")]
    Invalid(String),
    /// 面向用户的安全校验失败消息（由调用方保证不含路径/凭据/SQL，可直接展示）。
    #[error("validation: {0}")]
    Validation(String),
    #[error("cancelled: {0}")]
    Cancelled(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("unauthorized")]
    Unauthorized,
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("rate limited until {retry_at_ms}")]
    RateLimited { retry_at_ms: i64 },
    #[error("timeout: {0}")]
    Timeout(String),
    #[error("unavailable: {0}")]
    Unavailable(String),
    #[error("storage failure: {0}")]
    Storage(String),
    #[error("internal: {0}")]
    Internal(String),
    #[error("media not found")]
    MediaNotFound,
    #[error("media unsupported: {0}")]
    MediaUnsupported(String),
    #[error("gpu init failed: {0}")]
    GpuInitFailed(String),
    #[error("audio device failed: {0}")]
    AudioDeviceFailed(String),
    #[error("mpv ipc timeout: {0}")]
    MpvIpcTimeout(String),
    #[error("mpv crashed: {0}")]
    MpvCrashed(String),
    #[error("playback conflict: {0}")]
    PlaybackConflict(String),
    #[error("job not retryable: {0}")]
    JobNotRetryable(String),
    #[error("ai unavailable: {0}")]
    AiUnavailable(String),
    #[error("ai policy blocked: {0}")]
    AiPolicyBlocked(String),
    #[error("path rejected")]
    PathRejected,
    #[error("url rejected: {0}")]
    UrlRejected(String),
    #[error("database read only: {0}")]
    DbReadOnly(String),
    #[error("migration failed: {0}")]
    MigrationFailed(String),
}

impl DomainError {
    pub fn code(&self) -> ErrorCode {
        match self {
            DomainError::NotFound(_) => ErrorCode::NotFound,
            DomainError::Invalid(_) | DomainError::Validation(_) => ErrorCode::InvalidArgument,
            DomainError::Cancelled(_) => ErrorCode::Cancelled,
            DomainError::Conflict(_) => ErrorCode::Conflict,
            DomainError::Unauthorized => ErrorCode::Unauthorized,
            DomainError::Forbidden(_) => ErrorCode::Forbidden,
            DomainError::RateLimited { .. } => ErrorCode::RateLimited,
            DomainError::Timeout(_) => ErrorCode::Timeout,
            DomainError::Unavailable(_) => ErrorCode::Unavailable,
            DomainError::Storage(_) => ErrorCode::StorageFailure,
            DomainError::Internal(_) => ErrorCode::Internal,
            DomainError::MediaNotFound => ErrorCode::MediaNotFound,
            DomainError::MediaUnsupported(_) => ErrorCode::MediaUnsupported,
            DomainError::GpuInitFailed(_) => ErrorCode::GpuInitFailed,
            DomainError::AudioDeviceFailed(_) => ErrorCode::AudioDeviceFailed,
            DomainError::MpvIpcTimeout(_) => ErrorCode::MpvIpcTimeout,
            DomainError::MpvCrashed(_) => ErrorCode::MpvCrashed,
            DomainError::PlaybackConflict(_) => ErrorCode::PlaybackConflict,
            DomainError::JobNotRetryable(_) => ErrorCode::JobNotRetryable,
            DomainError::AiUnavailable(_) => ErrorCode::AiUnavailable,
            DomainError::AiPolicyBlocked(_) => ErrorCode::AiPolicyBlocked,
            DomainError::PathRejected => ErrorCode::PathRejected,
            DomainError::UrlRejected(_) => ErrorCode::UrlRejected,
            DomainError::DbReadOnly(_) => ErrorCode::DbReadOnly,
            DomainError::MigrationFailed(_) => ErrorCode::MigrationFailed,
        }
    }

    pub fn retryable(&self) -> bool {
        self.code().retryable()
    }

    /// 面向用户的安全消息：不包含路径、凭据、SQL 或原始外部错误文本。
    pub fn user_message(&self) -> String {
        match self {
            DomainError::NotFound(_) => "找不到对应的记录。".into(),
            DomainError::Invalid(_) => "请求参数无效。".into(),
            DomainError::Validation(message) => message.clone(),
            DomainError::Cancelled(_) => "已取消操作。".into(),
            DomainError::Conflict(_) => "当前操作与已有状态冲突。".into(),
            DomainError::Unauthorized => "凭据无效或已过期。".into(),
            DomainError::Forbidden(_) => "当前窗口不允许此操作。".into(),
            DomainError::RateLimited { .. } => "请求过于频繁，稍后自动重试。".into(),
            DomainError::Timeout(_) => "操作超时，请重试。".into(),
            DomainError::Unavailable(_) => "依赖服务暂时不可用。".into(),
            DomainError::Storage(_) => "本地存储读写失败。".into(),
            DomainError::Internal(_) => "内部错误，请查看诊断日志。".into(),
            DomainError::MediaNotFound => "媒体文件不存在或所在磁盘已离线。".into(),
            DomainError::MediaUnsupported(_) => "该文件的编码或容器暂不支持。".into(),
            DomainError::GpuInitFailed(_) => "图形设备初始化失败，可尝试切换渲染回退。".into(),
            DomainError::AudioDeviceFailed(_) => "音频输出设备不可用。".into(),
            DomainError::MpvIpcTimeout(_) => "播放器控制通道超时，会话将重启。".into(),
            DomainError::MpvCrashed(_) => "播放器进程异常退出。".into(),
            DomainError::PlaybackConflict(_) => "正在切换另一部媒体。".into(),
            DomainError::JobNotRetryable(_) => "该任务当前状态不可重试。".into(),
            DomainError::AiUnavailable(_) => "此设备暂不可用 AI 能力。".into(),
            DomainError::AiPolicyBlocked(reason) => match reason.as_str() {
                "reason:low_memory" => {
                    "可用内存不足，AI 任务已暂停，请关闭占用内存的程序后重试。".into()
                }
                "reason:low_disk" => "磁盘可用空间不足，AI 任务已暂停。".into(),
                "reason:playing" | "reason:fullscreen" => {
                    "正在播放视频，AI 索引任务已暂停，请在播放结束后重试。".into()
                }
                "reason:on_battery" => "正在使用电池供电，AI 任务已暂停。".into(),
                "reason:circuit_open" => "AI 运行时暂时不可用，任务已暂停。".into(),
                _ if reason == "ai disabled" => "AI 已在设置中关闭，请先启用 AI。".into(),
                _ => "AI 任务已按策略暂停。".into(),
            },
            DomainError::PathRejected => "路径未通过安全校验。".into(),
            DomainError::UrlRejected(_) => "链接未通过白名单校验。".into(),
            DomainError::DbReadOnly(_) => "数据库处于只读恢复模式。".into(),
            DomainError::MigrationFailed(_) => "数据库迁移失败，已恢复备份。".into(),
        }
    }
}

pub type DomainResult<T> = Result<T, DomainError>;
