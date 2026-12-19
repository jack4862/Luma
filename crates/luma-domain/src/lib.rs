//! Luma 领域层：实体、值对象、解析/评分、状态机与纯规则。
//!
//! 依赖方向只允许由外向内：这里不出现 async runtime、sqlx、reqwest、windows crate 或 Tauri DTO。

pub mod error;
pub mod ids;
pub mod parser;
pub mod playback;
pub mod policy;
pub mod progress;
pub mod rrf;
pub mod scoring;
pub mod settings;
pub mod subtitle;
pub mod tokenizer;
pub mod url;

pub use error::{DomainError, DomainResult, ErrorCode};
