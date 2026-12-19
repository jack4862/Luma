//! 设置与 TMDB 凭据。凭据只写入 Windows 凭据管理器，状态只返回“已配置/未配置”。

use crate::context::SharedPorts;
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::scoring::CandidateKind;
use luma_domain::settings::AppSettings;
use luma_ipc::TmdbStatus;

pub const TMDB_SERVICE: &str = "dev.luma.player/tmdb";
pub const TMDB_ACCOUNT: &str = "read_access_token";

pub async fn get(ports: &SharedPorts) -> DomainResult<AppSettings> {
    ports.settings.get().await
}

pub async fn update(ports: &SharedPorts, mut settings: AppSettings) -> DomainResult<AppSettings> {
    let previous = ports
        .settings
        .get()
        .await
        .unwrap_or_else(|_| AppSettings::default());
    settings.normalize_player_fields();
    settings.normalize_metadata_fields();
    settings.image_cache_max_bytes = settings
        .image_cache_max_bytes
        .clamp(100_000_000, 8_000_000_000);
    settings.image_cache_max_items = settings.image_cache_max_items.clamp(100, 20_000);
    settings.offline_grace_hours = settings.offline_grace_hours.clamp(0, 24 * 30);
    settings.offline_grace_scans = settings.offline_grace_scans.clamp(0, 20);
    ports.settings.put(&settings).await?;
    // 仅元数据相关设置变化时刷新适配器（避免音量/快捷键等保存导致缓存清空与多余请求）。
    if previous.metadata_source != settings.metadata_source
        || previous.tmdb_enabled != settings.tmdb_enabled
        || previous.tmdb_language != settings.tmdb_language
    {
        ports.metadata.refresh().await?;
        // 数据源或启停变化后，主动为历史未识别作品补一轮匹配。
        if previous.metadata_source != settings.metadata_source
            || previous.tmdb_enabled != settings.tmdb_enabled
        {
            let _ = crate::library::rematch_unmatched(ports).await;
        }
    }
    ports.events.publish(
        "settings_changed",
        serde_json::json!({ "aiEnabled": settings.ai_enabled }),
    );
    Ok(settings)
}

fn valid_token(token: &str) -> bool {
    let t = token.trim();
    if t.is_empty() || t.len() > 2048 {
        return false;
    }
    // v3 API key：32 位十六进制；v4 read access token：JWT。
    let is_hex32 = t.len() == 32 && t.chars().all(|c| c.is_ascii_hexdigit());
    let is_jwt = t.starts_with("eyJ") && t.matches('.').count() == 2;
    is_hex32 || is_jwt
}

pub async fn set_tmdb_token(ports: &SharedPorts, token: &str) -> DomainResult<TmdbStatus> {
    let trimmed = token.trim();
    if !valid_token(trimmed) {
        return Err(DomainError::Validation(
            "凭据格式不正确：请填写 32 位十六进制 API Key 或 v4 Read Access Token（JWT）。".into(),
        ));
    }
    ports
        .credentials
        .set(TMDB_SERVICE, TMDB_ACCOUNT, trimmed)
        .await?;
    ports.metadata.refresh().await?;
    // 新凭据保存后立即为未识别作品排队匹配，无需重新扫描或逐个手动匹配。
    let _ = crate::library::rematch_unmatched(ports).await;
    Ok(ports.metadata.status())
}

pub async fn clear_tmdb_token(ports: &SharedPorts) -> DomainResult<TmdbStatus> {
    ports.credentials.delete(TMDB_SERVICE, TMDB_ACCOUNT).await?;
    ports.metadata.refresh().await?;
    // 清除凭据后 auto 模式会回退免费公开源，同样为未识别作品补一轮匹配。
    let _ = crate::library::rematch_unmatched(ports).await;
    Ok(ports.metadata.status())
}

pub async fn test_tmdb(ports: &SharedPorts) -> DomainResult<TmdbStatus> {
    let status = ports.metadata.status();
    if !status.configured {
        return Err(DomainError::Unauthorized);
    }
    let hits = ports
        .metadata
        .search("The Matrix", Some(1999), CandidateKind::Movie)
        .await?;
    if hits.is_empty() {
        // 接口连通但没有任何结果，同样视为连接测试失败，避免“假成功”。
        return Err(DomainError::NotFound("测试查询没有返回结果".into()));
    }
    Ok(ports.metadata.status())
}
