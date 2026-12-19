//! 端口集合与任务执行上下文。

use crate::ports::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Ports {
    pub library: Arc<dyn LibraryRepo>,
    pub sources: Arc<dyn SourceRepo>,
    pub files: Arc<dyn FileRepo>,
    pub items: Arc<dyn ItemRepo>,
    pub progress: Arc<dyn ProgressRepo>,
    pub jobs: Arc<dyn JobRepo>,
    pub outbox: Arc<dyn OutboxRepo>,
    pub sessions: Arc<dyn SessionRepo>,
    pub metadata: Arc<dyn MetadataPort>,
    pub images: Arc<dyn ImagePort>,
    pub prober: Arc<dyn ProberPort>,
    pub subtitles: Arc<dyn SubtitlePort>,
    pub credentials: Arc<dyn CredentialStore>,
    pub settings: Arc<dyn SettingsRepo>,
    pub fs: Arc<dyn FileSystemPort>,
    pub chunks: Arc<dyn ChunkRepo>,
    pub player: Arc<dyn PlayerPort>,
    pub ai_runtime: Arc<dyn AiRuntimePort>,
    pub vector: Arc<dyn VectorIndexPort>,
    pub system: Arc<dyn SystemPort>,
    pub events: Arc<dyn EventPublisher>,
    pub diagnostics: Arc<dyn Diagnostics>,
    /// 应用数据目录（策略闸门与诊断使用）。
    pub data_dir: String,
}

pub type SharedPorts = Arc<Ports>;

/// 每个在跑任务的取消标志。
#[derive(Clone, Default)]
pub struct CancelRegistry {
    inner: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl CancelRegistry {
    pub fn flag(&self, job_id: &str) -> Arc<AtomicBool> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .entry(job_id.to_string())
            .or_insert_with(|| Arc::new(AtomicBool::new(false)))
            .clone()
    }

    pub fn cancel(&self, job_id: &str) {
        self.flag(job_id).store(true, Ordering::SeqCst);
    }

    pub fn clear(&self, job_id: &str) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(job_id);
    }

    pub fn is_cancelled(&self, job_id: &str) -> bool {
        self.flag(job_id).load(Ordering::SeqCst)
    }
}

#[derive(Clone)]
pub struct JobContext {
    pub ports: SharedPorts,
    pub cancels: CancelRegistry,
}

impl JobContext {
    pub fn new(ports: SharedPorts) -> Self {
        Self {
            ports,
            cancels: CancelRegistry::default(),
        }
    }
}
