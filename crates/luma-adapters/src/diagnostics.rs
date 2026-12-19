//! 诊断计数器与内存事件发布器（测试与无窗口环境使用）。

use luma_application::ports::{Diagnostics, EventPublisher};
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
pub struct Counters {
    inner: Mutex<HashMap<String, i64>>,
}

impl Counters {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Diagnostics for Counters {
    fn incr(&self, name: &str) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        *guard.entry(name.to_string()).or_insert(0) += 1;
    }

    fn snapshot(&self) -> Vec<(String, i64)> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut out: Vec<(String, i64)> = guard.iter().map(|(k, v)| (k.clone(), *v)).collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }
}

/// 收集事件，便于集成测试断言副作用。
#[derive(Default)]
pub struct MemoryEvents {
    inner: Mutex<Vec<(String, serde_json::Value)>>,
}

impl MemoryEvents {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn drain(&self) -> Vec<(String, serde_json::Value)> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    }

    pub fn count(&self, event: &str) -> usize {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.iter().filter(|(name, _)| name == event).count()
    }
}

impl EventPublisher for MemoryEvents {
    fn publish(&self, event: &str, payload: serde_json::Value) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.push((event.to_string(), payload));
    }

    fn progress(&self, job_id: &str, progress: &luma_ipc::JobProgress) {
        self.publish(
            "job_progress",
            serde_json::json!({ "jobId": job_id, "progress": progress }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_accumulate_and_sort() {
        let c = Counters::new();
        c.incr("b");
        c.incr("a");
        c.incr("a");
        let snap = c.snapshot();
        assert_eq!(snap, vec![("a".to_string(), 2), ("b".to_string(), 1)]);
    }

    #[test]
    fn memory_events_collect() {
        let e = MemoryEvents::new();
        e.publish("x", serde_json::json!({ "a": 1 }));
        assert_eq!(e.count("x"), 1);
        assert_eq!(e.drain().len(), 1);
        assert_eq!(e.count("x"), 0);
    }
}
