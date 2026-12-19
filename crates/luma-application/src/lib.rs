//! Luma 应用层：端口、用例编排与任务调度。依赖方向只指向领域层。

pub mod ai;
pub mod context;
pub mod handlers;
pub mod jobs;
pub mod library;
pub mod metadata;
pub mod playback;
pub mod ports;
pub mod records;
pub mod search;
pub mod settings;

pub use context::{CancelRegistry, JobContext, Ports, SharedPorts};
pub use jobs::{JobDispatcher, JobHandler, OutboxRelay};
pub use playback::PlaybackService;
