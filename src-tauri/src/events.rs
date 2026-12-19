//! 事件发布：把应用层事件转成 Tauri 全局事件。

use luma_application::ports::EventPublisher;
use luma_ipc::JobProgress;
use tauri::{AppHandle, Emitter};

pub struct TauriEvents {
    app: AppHandle,
}

impl TauriEvents {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl EventPublisher for TauriEvents {
    fn publish(&self, event: &str, payload: serde_json::Value) {
        if let Err(err) = self.app.emit(event, payload) {
            tracing::warn!(event, error = %err, "事件发布失败");
        }
    }

    fn progress(&self, job_id: &str, progress: &JobProgress) {
        if let Err(err) = self.app.emit("job_progress", progress) {
            tracing::warn!(job_id, error = %err, "任务进度发布失败");
        }
    }
}
