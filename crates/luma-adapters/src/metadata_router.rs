//! 元数据路由：在 TMDB（自带凭据）与免密钥公开源（Cinemeta + TVmaze）之间选择。
//!
//! - `auto`（默认）：已保存 TMDB 凭据时使用 TMDB，否则自动使用免费公开源；
//! - `tmdb`：仅使用 TMDB（未配置凭据时无元数据源）；
//! - `public`：仅使用免费公开源；
//! - 关闭“启用在线元数据”后，两者均停用；
//! - 详情按 ID 命名空间路由（位 51 起的标记非 0 为公开源），已绑定的条目不受切换数据源影响。

use async_trait::async_trait;
use luma_application::ports::{CredentialStore, MetadataPort, SettingsRepo};
use luma_application::records::MetadataDetails;
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::scoring::{Candidate, CandidateKind};
use luma_ipc::TmdbStatus;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use crate::public_meta::{is_public_id, PublicMetaAdapter};
use crate::tmdb::TmdbAdapter;

const LABEL_TMDB: &str = "TMDB";
const LABEL_PUBLIC: &str = "免费公开源（Cinemeta + TVmaze）";

#[derive(Debug, Clone)]
struct RouterSettings {
    enabled: bool,
    source: String,
    language: String,
}

pub struct MetadataRouter {
    tmdb: TmdbAdapter,
    public: PublicMetaAdapter,
    settings: Arc<dyn SettingsRepo>,
    state: Arc<Mutex<RouterSettings>>,
}

impl MetadataRouter {
    pub fn new(credentials: Arc<dyn CredentialStore>, settings: Arc<dyn SettingsRepo>) -> Self {
        Self {
            tmdb: TmdbAdapter::new(credentials, settings.clone()),
            public: PublicMetaAdapter::new(),
            settings,
            state: Arc::new(Mutex::new(RouterSettings {
                enabled: true,
                source: "auto".into(),
                language: "zh-CN".into(),
            })),
        }
    }

    fn effective_provider(&self, tmdb_status: &TmdbStatus) -> &'static str {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.enabled {
            return "none";
        }
        match guard.source.as_str() {
            "tmdb" => {
                if tmdb_status.token_configured {
                    "tmdb"
                } else {
                    "none"
                }
            }
            "public" => "public",
            // auto：凭据优先，没有凭据直接使用免费公开源。
            _ => {
                if tmdb_status.token_configured {
                    "tmdb"
                } else {
                    "public"
                }
            }
        }
    }
}

#[async_trait]
impl MetadataPort for MetadataRouter {
    async fn search(
        &self,
        title: &str,
        year: Option<i32>,
        kind: CandidateKind,
    ) -> DomainResult<Vec<Candidate>> {
        let tmdb_status = self.tmdb.status();
        match self.effective_provider(&tmdb_status) {
            "tmdb" => self.tmdb.search(title, year, kind).await,
            "public" => self.public.search(title, year, kind).await,
            _ => Ok(Vec::new()),
        }
    }

    async fn manual_search(&self, query: &str) -> DomainResult<Vec<Candidate>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let (enabled, source) = {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (guard.enabled, guard.source.clone())
        };
        if !enabled {
            return Ok(Vec::new());
        }
        let tmdb_configured = self.tmdb.status().token_configured;
        let use_tmdb = tmdb_configured && source != "public";
        let use_public = source != "tmdb";

        let mut out: Vec<Candidate> = Vec::new();
        let mut first_error: Option<DomainError> = None;

        // 编号精准匹配：`tmdb:<id>` / `id:<id>` 只按编号解析；纯数字同时尝试编号与关键词。
        if use_tmdb {
            let lower = q.to_ascii_lowercase();
            let id_query = if let Some(rest) = lower
                .strip_prefix("tmdb:")
                .or_else(|| lower.strip_prefix("id:"))
            {
                rest.trim().parse::<i64>().ok().map(|id| (id, true))
            } else if q.chars().all(|c| c.is_ascii_digit()) && q.len() <= 9 {
                q.parse::<i64>().ok().map(|id| (id, false))
            } else {
                None
            };
            if let Some((id, only_id)) = id_query {
                for kind in [CandidateKind::Movie, CandidateKind::Series] {
                    if let Ok(Some(details)) = self.tmdb.details(id, kind).await {
                        let year = details
                            .release_date
                            .as_ref()
                            .and_then(|d| d.get(0..4))
                            .and_then(|y| y.parse::<i32>().ok());
                        out.push(Candidate {
                            tmdb_id: id,
                            kind,
                            title: details.title.clone(),
                            original_title: details.original_title.clone(),
                            year,
                            popularity_prior: 1.0,
                            seasons: details.seasons.clone(),
                            poster_path: details.poster_path.clone(),
                            overview: details.overview.clone(),
                        });
                    }
                }
                if only_id {
                    return Ok(dedupe_candidates(out));
                }
            }
        }

        if use_tmdb {
            match self.tmdb.manual_search(q).await {
                Ok(hits) => out.extend(hits),
                Err(err) => first_error = Some(err),
            }
        }
        if use_public {
            match self.public.manual_search(q).await {
                Ok(hits) => out.extend(hits),
                Err(err) => {
                    if first_error.is_none() {
                        first_error = Some(err);
                    }
                }
            }
        }
        if out.is_empty() {
            if let Some(err) = first_error {
                return Err(err);
            }
        }
        Ok(dedupe_candidates(out))
    }

    async fn details(&self, id: i64, kind: CandidateKind) -> DomainResult<Option<MetadataDetails>> {
        let tmdb_status = self.tmdb.status();
        let provider = self.effective_provider(&tmdb_status);
        if provider == "none" {
            return Ok(None);
        }
        if is_public_id(id) {
            // 免费公开源已随“启用在线元数据”一起启停；命名空间 ID 始终由公开源解析。
            self.public.details(id, kind).await
        } else {
            self.tmdb.details(id, kind).await
        }
    }

    fn status(&self) -> TmdbStatus {
        let tmdb_status = self.tmdb.status();
        let public_status = self.public.status();
        let provider = self.effective_provider(&tmdb_status);
        let (provider_label, circuit_open, retry_at_ms, last_error, image_base_url) = match provider
        {
            "tmdb" => (
                LABEL_TMDB,
                tmdb_status.circuit_open,
                tmdb_status.retry_at_ms,
                tmdb_status.last_error.clone(),
                tmdb_status.image_base_url.clone(),
            ),
            "public" => (
                LABEL_PUBLIC,
                public_status.circuit_open,
                public_status.retry_at_ms,
                public_status.last_error.clone(),
                None,
            ),
            _ => ("未启用", false, None, None, None),
        };
        let settings = self.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let configured = provider != "none";
        TmdbStatus {
            configured,
            provider: provider.to_string(),
            provider_label: provider_label.to_string(),
            token_configured: tmdb_status.token_configured,
            public_available: public_status.available && settings.enabled,
            language: settings.language,
            circuit_open,
            retry_at_ms,
            last_error,
            image_base_url,
        }
    }

    async fn refresh(&self) -> DomainResult<()> {
        self.tmdb.refresh().await?;
        let settings = self.settings.get().await?;
        let mut normalized = settings.clone();
        normalized.normalize_metadata_fields();
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.enabled = settings.tmdb_enabled;
            guard.source = normalized.metadata_source.clone();
            guard.language = normalized.tmdb_language.clone();
        }
        self.public.set_enabled(settings.tmdb_enabled);
        Ok(())
    }
}

fn dedupe_candidates(candidates: Vec<Candidate>) -> Vec<Candidate> {
    let mut seen: HashSet<(&'static str, i64)> = HashSet::new();
    let mut out = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let kind = match candidate.kind {
            CandidateKind::Movie => "movie",
            CandidateKind::Series => "series",
        };
        if seen.insert((kind, candidate.tmdb_id)) {
            out.push(candidate);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use luma_application::settings::{TMDB_ACCOUNT, TMDB_SERVICE};
    use luma_domain::settings::AppSettings;
    use std::sync::Mutex as StdMutex;

    use crate::credentials::MemoryCredentialStore;

    struct FakeSettings(StdMutex<AppSettings>);

    #[async_trait]
    impl SettingsRepo for FakeSettings {
        async fn get(&self) -> DomainResult<AppSettings> {
            Ok(self.0.lock().unwrap().clone())
        }
        async fn put(&self, settings: &AppSettings) -> DomainResult<()> {
            *self.0.lock().unwrap() = settings.clone();
            Ok(())
        }
    }

    fn router(settings: AppSettings) -> (MetadataRouter, Arc<MemoryCredentialStore>) {
        let creds = Arc::new(MemoryCredentialStore::default());
        let repo = Arc::new(FakeSettings(StdMutex::new(settings)));
        let router = MetadataRouter::new(creds.clone(), repo);
        (router, creds)
    }

    async fn set_token(creds: &MemoryCredentialStore) {
        creds
            .set(
                TMDB_SERVICE,
                TMDB_ACCOUNT,
                "0123456789abcdef0123456789abcdef",
            )
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn auto_without_token_uses_public_source() {
        let (router, _) = router(AppSettings::default());
        router.refresh().await.unwrap();
        let status = router.status();
        assert_eq!(status.provider, "public");
        assert!(status.configured);
        assert!(!status.token_configured);
        assert!(!status.circuit_open);
        assert!(status.provider_label.contains("Cinemeta"));
    }

    #[tokio::test]
    async fn auto_with_token_prefers_tmdb_without_network() {
        let (router, creds) = router(AppSettings::default());
        set_token(&creds).await;
        router.refresh().await.unwrap();
        let status = router.status();
        assert_eq!(status.provider, "tmdb");
        assert!(status.configured);
        assert!(status.token_configured);
        assert_eq!(status.provider_label, "TMDB");
    }

    #[tokio::test]
    async fn explicit_tmdb_without_token_has_no_provider() {
        let settings = AppSettings {
            metadata_source: "tmdb".into(),
            ..AppSettings::default()
        };
        let (router, _) = router(settings);
        router.refresh().await.unwrap();
        let status = router.status();
        assert_eq!(status.provider, "none");
        assert!(!status.configured);
        assert!(router
            .search("The Matrix", Some(1999), CandidateKind::Movie)
            .await
            .unwrap()
            .is_empty());
        assert!(router
            .details(603, CandidateKind::Movie)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn explicit_public_ignores_saved_token() {
        let settings = AppSettings {
            metadata_source: "public".into(),
            ..AppSettings::default()
        };
        let (router, creds) = router(settings);
        set_token(&creds).await;
        router.refresh().await.unwrap();
        let status = router.status();
        assert_eq!(status.provider, "public");
        assert!(status.configured);
        assert!(status.token_configured);
        assert!(status.public_available);
    }

    #[tokio::test]
    async fn disabled_metadata_turns_off_both_sources() {
        let settings = AppSettings {
            tmdb_enabled: false,
            ..AppSettings::default()
        };
        let (router, creds) = router(settings);
        set_token(&creds).await;
        router.refresh().await.unwrap();
        let status = router.status();
        assert_eq!(status.provider, "none");
        assert!(!status.configured);
        assert!(!status.public_available);
        assert!(!router.public.is_enabled());
        assert!(router
            .search("The Matrix", Some(1999), CandidateKind::Movie)
            .await
            .unwrap()
            .is_empty());
        // 关闭后旧 ID 的详情也不再请求外网。
        assert!(router
            .details(603, CandidateKind::Movie)
            .await
            .unwrap()
            .is_none());
    }
}
