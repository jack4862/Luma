//! 生成 `apps/desktop-web/src/bindings.ts`。
//!
//! 用法：`cargo run -p luma-ipc --bin export-bindings`（可在 `--release` 下运行）。
//! 生成后用 `git diff --exit-code apps/desktop-web/src/bindings.ts` 检查漂移。

use luma_ipc::*;
use specta::Type;

fn touch<T: Type>() {
    let mut defs = specta::TypeDefs::new();
    let opts = specta::DefOpts {
        parent_inline: false,
        type_map: &mut defs,
    };
    let _ = <T as Type>::definition(opts);
}

fn main() {
    // 显式引用每个跨边界类型，确保其注册函数被链接进本二进制。
    touch::<AppError>();
    touch::<AppSnapshot>();
    touch::<SourceSummary>();
    touch::<OnlineState>();
    touch::<JobCounts>();
    touch::<KindCount>();
    touch::<TmdbStatus>();
    touch::<AiStatus>();
    touch::<ActiveSession>();
    touch::<WindowRectDto>();
    touch::<DiagnosticsInfo>();
    touch::<CounterEntry>();
    touch::<ItemKind>();
    touch::<SortKey>();
    touch::<LibraryQuery>();
    touch::<MediaCard>();
    touch::<MediaCardPage>();
    touch::<MediaDetail>();
    touch::<FileSummary>();
    touch::<ItemAiStatus>();
    touch::<JobSummary>();
    touch::<JobSummaryPage>();
    touch::<JobProgress>();
    touch::<ScanReceipt>();
    touch::<PlayRequest>();
    touch::<PlaybackReceipt>();
    touch::<PlaybackCommand>();
    touch::<PlaybackMediaInfo>();
    touch::<PreviewFrameDto>();
    touch::<VideoStreamInfo>();
    touch::<AudioStreamInfo>();
    touch::<BufferStatusInfo>();
    touch::<RenderStatusInfo>();
    touch::<PlaybackSubscribeRequest>();
    touch::<CommandReceipt>();
    touch::<MatchCandidateDto>();
    touch::<MatchCandidatePage>();
    touch::<MatchConfirmRequest>();
    touch::<MatchImpact>();
    touch::<SearchRequest>();
    touch::<SearchResult>();
    touch::<SearchPage>();
    touch::<AiToggleRequest>();
    touch::<TokenRequest>();
    touch::<LinkRequest>();
    // 领域类型（同样跨边界）
    touch::<luma_domain::error::ErrorCode>();
    touch::<luma_domain::playback::PlaybackState>();
    touch::<luma_domain::playback::EndReason>();
    touch::<luma_domain::playback::TrackKind>();
    touch::<luma_domain::playback::TrackInfo>();
    touch::<luma_domain::playback::ChapterInfo>();
    touch::<luma_domain::playback::PlayerSnapshot>();
    touch::<luma_domain::playback::PlaybackEvent>();
    touch::<luma_domain::policy::PolicyDecision>();
    touch::<luma_domain::policy::PolicyOutcome>();
    touch::<luma_domain::scoring::CandidateKind>();
    touch::<luma_domain::scoring::MatchState>();
    touch::<luma_domain::scoring::ScoreBreakdown>();
    touch::<luma_domain::settings::AppSettings>();
    touch::<luma_domain::settings::ShortcutBinding>();
    touch::<luma_domain::settings::FeatureFlags>();

    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "apps/desktop-web/src/bindings.ts".to_string());
    if let Some(parent) = std::path::Path::new(&out).parent() {
        std::fs::create_dir_all(parent).expect("create bindings dir");
    }
    let conf =
        specta::ts::ExportConfiguration::new().bigint(specta::ts::BigIntExportBehavior::Number);
    specta::export::ts_with_cfg(&out, &conf).expect("export bindings");
    println!("bindings written to {out}");
}
