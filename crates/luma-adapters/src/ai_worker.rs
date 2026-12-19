//! AI 运行时与向量索引端口的“不可用”实现。
//!
//! 1.0 的必做基线是字幕文本 → 分段 → FTS5 检索，不依赖任何 ML 推理。
//! Windows ML Worker 与向量索引在方案中为可选项、默认关闭，这里如实报告不可用，
//! 上层必须走真实降级路径（只显示词法检索结果），不允许伪造能力。

use async_trait::async_trait;
use luma_application::ports::{AiRuntimePort, VectorIndexPort};
use luma_application::records::{AiCapabilities, VectorEntry};
use luma_domain::error::{DomainError, DomainResult};

#[derive(Debug, Clone, Copy, Default)]
pub struct UnavailableAiRuntime;

#[async_trait]
impl AiRuntimePort for UnavailableAiRuntime {
    async fn capabilities(&self) -> DomainResult<Option<AiCapabilities>> {
        Ok(None)
    }

    async fn embed(&self, _texts: &[String]) -> DomainResult<Vec<Vec<f32>>> {
        Err(DomainError::AiUnavailable(
            "未内置 Windows ML 运行时".into(),
        ))
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NoVectorIndex;

#[async_trait]
impl VectorIndexPort for NoVectorIndex {
    fn available(&self) -> bool {
        false
    }

    async fn upsert(&self, _entries: &[VectorEntry]) -> DomainResult<()> {
        Err(DomainError::AiUnavailable("向量索引未启用".into()))
    }

    async fn query(&self, _vector: &[f32], _top_k: usize) -> DomainResult<Vec<(i64, f32)>> {
        Ok(Vec::new())
    }

    async fn delete_item(&self, _item_id: &str) -> DomainResult<()> {
        Ok(())
    }

    async fn model_hash(&self) -> DomainResult<Option<String>> {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn runtime_reports_unavailable() {
        let rt = UnavailableAiRuntime;
        assert!(rt.capabilities().await.unwrap().is_none());
        assert!(rt.embed(&["x".into()]).await.is_err());
    }

    #[tokio::test]
    async fn vector_index_is_disabled() {
        let idx = NoVectorIndex;
        assert!(!idx.available());
        assert!(idx.query(&[0.1], 5).await.unwrap().is_empty());
        assert!(idx.model_hash().await.unwrap().is_none());
    }
}
