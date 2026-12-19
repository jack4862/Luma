//! TMDB 元数据适配器（BYO Token）。
//!
//! - 凭据只来自 Windows 凭据管理器，状态只暴露“是否已配置”；
//! - 所有请求都经过 `validate_https_url` 白名单校验；
//! - 最小请求间隔 + 连续失败熔断 + 内存缓存，避免打爆配额。

use async_trait::async_trait;
use luma_application::ports::{CredentialStore, MetadataPort, SettingsRepo};
use luma_application::records::{now_ms, MetadataDetails};
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::scoring::{Candidate, CandidateKind};
use luma_domain::url::{validate_https_url, TMDB_API_HOST};
use luma_ipc::TmdbStatus;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use url::Url;

const API_BASE: &str = "https://api.themoviedb.org/3";
pub const TMDB_IMAGE_HOST: &str = "image.tmdb.org";
const MIN_INTERVAL_MS: i64 = 250;
const SEARCH_TTL_MS: i64 = 10 * 60 * 1000;
const DETAILS_TTL_MS: i64 = 60 * 60 * 1000;
const CACHE_LIMIT: usize = 256;
const CIRCUIT_THRESHOLD: u32 = 5;

#[derive(Default)]
struct TmdbState {
    token: Option<String>,
    language: String,
    enabled: bool,
    consecutive_failures: u32,
    circuit_open_until: Option<i64>,
    last_error: Option<String>,
    next_request_at: i64,
}

struct CacheEntry<T> {
    expires_at: i64,
    value: T,
}

pub struct TmdbAdapter {
    http: reqwest::Client,
    credentials: Arc<dyn CredentialStore>,
    settings: Arc<dyn SettingsRepo>,
    state: Arc<Mutex<TmdbState>>,
    search_cache: Arc<Mutex<HashMap<String, CacheEntry<Vec<Candidate>>>>>,
    details_cache: Arc<Mutex<HashMap<i64, CacheEntry<MetadataDetails>>>>,
}

impl TmdbAdapter {
    pub fn new(credentials: Arc<dyn CredentialStore>, settings: Arc<dyn SettingsRepo>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent(concat!("Luma/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self {
            http,
            credentials,
            settings,
            state: Arc::new(Mutex::new(TmdbState {
                language: "zh-CN".into(),
                enabled: true,
                ..Default::default()
            })),
            search_cache: Arc::new(Mutex::new(HashMap::new())),
            details_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn snapshot_state(&self) -> (Option<String>, String, bool) {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (guard.token.clone(), guard.language.clone(), guard.enabled)
    }

    fn configured(&self) -> bool {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.enabled && guard.token.is_some()
    }

    fn circuit_retry_at(&self) -> Option<i64> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match guard.circuit_open_until {
            Some(until) if until > now_ms() => Some(until),
            _ => None,
        }
    }

    fn record_success(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.consecutive_failures = 0;
        guard.circuit_open_until = None;
        guard.last_error = None;
    }

    fn record_failure(&self, err: &DomainError) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.last_error = Some(err.code().as_str().to_string());
        if !err.retryable() {
            return;
        }
        guard.consecutive_failures = guard.consecutive_failures.saturating_add(1);
        if guard.consecutive_failures >= CIRCUIT_THRESHOLD {
            let extra = guard.consecutive_failures - CIRCUIT_THRESHOLD;
            let backoff = 60_000i64.saturating_mul(1i64 << extra.min(5));
            guard.circuit_open_until = Some(now_ms() + backoff.min(30 * 60 * 1000));
        }
    }

    async fn wait_rate_limit(&self) {
        let wait = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let now = now_ms();
            let wait = (guard.next_request_at - now).clamp(0, 2_000);
            guard.next_request_at = now + wait + MIN_INTERVAL_MS;
            wait
        };
        if wait > 0 {
            tokio::time::sleep(Duration::from_millis(wait as u64)).await;
        }
    }

    fn build_url(&self, path: &str, params: &[(&str, String)]) -> DomainResult<Url> {
        let raw = format!("{API_BASE}{path}");
        let mut url = validate_https_url(&raw, &[TMDB_API_HOST])?;
        {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in params {
                pairs.append_pair(key, value);
            }
        }
        Ok(url)
    }

    async fn get(&self, url: Url) -> DomainResult<serde_json::Value> {
        if let Some(retry_at) = self.circuit_retry_at() {
            return Err(DomainError::RateLimited {
                retry_at_ms: retry_at,
            });
        }
        let (token, _, _) = self.snapshot_state();
        let Some(token) = token else {
            return Err(DomainError::Unauthorized);
        };

        self.wait_rate_limit().await;

        let is_v3_key = token.len() == 32 && token.chars().all(|c| c.is_ascii_hexdigit());
        let mut request = self.http.get(url);
        if is_v3_key {
            request = request.query(&[("api_key", token.as_str())]);
        } else {
            request = request.bearer_auth(&token);
        }

        let result = async {
            let response = request.send().await.map_err(|e| {
                if e.is_timeout() {
                    DomainError::Timeout("tmdb".into())
                } else {
                    DomainError::Unavailable("tmdb network".into())
                }
            })?;
            let status = response.status();
            match status.as_u16() {
                200 => {}
                401 | 403 => return Err(DomainError::Unauthorized),
                404 => return Err(DomainError::NotFound("tmdb resource".into())),
                429 => {
                    let retry_after = response
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.parse::<i64>().ok())
                        .unwrap_or(5);
                    return Err(DomainError::RateLimited {
                        retry_at_ms: now_ms() + retry_after * 1000,
                    });
                }
                500..=599 => return Err(DomainError::Unavailable(format!("tmdb http {status}"))),
                other => return Err(DomainError::Invalid(format!("tmdb http {other}"))),
            }
            response
                .json::<serde_json::Value>()
                .await
                .map_err(|_| DomainError::Unavailable("tmdb body".into()))
        }
        .await;

        match &result {
            Ok(_) => self.record_success(),
            Err(err) => self.record_failure(err),
        }
        result
    }

    fn cache_search(&self, key: String, value: Vec<Candidate>) {
        let mut guard = self.search_cache.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= CACHE_LIMIT {
            guard.clear();
        }
        guard.insert(
            key,
            CacheEntry {
                expires_at: now_ms() + SEARCH_TTL_MS,
                value,
            },
        );
    }

    fn cached_search(&self, key: &str) -> Option<Vec<Candidate>> {
        let guard = self.search_cache.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.get(key)?;
        if entry.expires_at <= now_ms() {
            return None;
        }
        Some(entry.value.clone())
    }

    fn cached_details(&self, id: i64) -> Option<MetadataDetails> {
        let guard = self.details_cache.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.get(&id)?;
        if entry.expires_at <= now_ms() {
            return None;
        }
        Some(entry.value.clone())
    }

    fn cache_details(&self, id: i64, value: MetadataDetails) {
        let mut guard = self.details_cache.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= CACHE_LIMIT {
            guard.clear();
        }
        guard.insert(
            id,
            CacheEntry {
                expires_at: now_ms() + DETAILS_TTL_MS,
                value,
            },
        );
    }
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    results: Vec<SearchItem>,
}

#[derive(Debug, Deserialize)]
struct SearchItem {
    id: i64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    original_title: Option<String>,
    #[serde(default)]
    original_name: Option<String>,
    #[serde(default)]
    release_date: Option<String>,
    #[serde(default)]
    first_air_date: Option<String>,
    #[serde(default)]
    popularity: Option<f64>,
    #[serde(default)]
    poster_path: Option<String>,
    #[serde(default)]
    overview: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DetailsResponse {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    original_title: Option<String>,
    #[serde(default)]
    original_name: Option<String>,
    #[serde(default)]
    overview: Option<String>,
    #[serde(default)]
    release_date: Option<String>,
    #[serde(default)]
    first_air_date: Option<String>,
    #[serde(default)]
    runtime: Option<i32>,
    #[serde(default)]
    episode_run_time: Option<Vec<i32>>,
    #[serde(default)]
    vote_average: Option<f64>,
    #[serde(default)]
    genres: Option<Vec<Genre>>,
    #[serde(default)]
    poster_path: Option<String>,
    #[serde(default)]
    backdrop_path: Option<String>,
    #[serde(default)]
    seasons: Option<Vec<Season>>,
}

#[derive(Debug, Deserialize)]
struct Genre {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Season {
    #[serde(default)]
    season_number: Option<i32>,
}

fn year_of(date: &Option<String>) -> Option<i32> {
    date.as_ref()
        .and_then(|d| d.get(0..4))
        .and_then(|y| y.parse::<i32>().ok())
}

fn popularity_prior(popularity: Option<f64>) -> f64 {
    let p = popularity.unwrap_or(0.0).max(0.0);
    (p / (p + 25.0)).clamp(0.0, 1.0)
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.trim().is_empty())
}

fn map_search_item(item: SearchItem, kind: CandidateKind) -> Option<Candidate> {
    let title = match kind {
        CandidateKind::Movie => non_empty(item.title).or_else(|| non_empty(item.name)),
        CandidateKind::Series => non_empty(item.name).or_else(|| non_empty(item.title)),
    }?;
    let original = match kind {
        CandidateKind::Movie => non_empty(item.original_title),
        CandidateKind::Series => non_empty(item.original_name),
    };
    let date = match kind {
        CandidateKind::Movie => item.release_date,
        CandidateKind::Series => item.first_air_date,
    };
    Some(Candidate {
        tmdb_id: item.id,
        kind,
        title,
        original_title: original,
        year: year_of(&date),
        popularity_prior: popularity_prior(item.popularity),
        // 搜索结果不含季信息；留空表示“未知”，评分器不会据此判定硬冲突。
        seasons: Vec::new(),
        poster_path: non_empty(item.poster_path),
        overview: non_empty(item.overview),
    })
}

fn map_details(raw: DetailsResponse, kind: CandidateKind) -> MetadataDetails {
    let title = match kind {
        CandidateKind::Movie => non_empty(raw.title).or_else(|| non_empty(raw.name)),
        CandidateKind::Series => non_empty(raw.name).or_else(|| non_empty(raw.title)),
    }
    .unwrap_or_default();
    let original_title = match kind {
        CandidateKind::Movie => non_empty(raw.original_title),
        CandidateKind::Series => non_empty(raw.original_name),
    };
    let date = match kind {
        CandidateKind::Movie => raw.release_date,
        CandidateKind::Series => raw.first_air_date,
    };
    let runtime_min = raw.runtime.or_else(|| {
        raw.episode_run_time
            .as_ref()
            .and_then(|v| v.first().copied())
    });
    let seasons = raw
        .seasons
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| s.season_number)
        .filter(|n| *n > 0)
        .collect();
    MetadataDetails {
        title,
        original_title,
        overview: non_empty(raw.overview),
        release_date: non_empty(date.clone()),
        runtime_min,
        vote_average_x10: raw.vote_average.map(|v| (v * 10.0).round() as i32),
        genres: raw
            .genres
            .unwrap_or_default()
            .into_iter()
            .filter_map(|g| non_empty(g.name))
            .collect(),
        poster_path: non_empty(raw.poster_path),
        backdrop_path: non_empty(raw.backdrop_path),
        seasons,
        dominant_color: None,
    }
}

#[async_trait]
impl MetadataPort for TmdbAdapter {
    async fn search(
        &self,
        title: &str,
        year: Option<i32>,
        kind: CandidateKind,
    ) -> DomainResult<Vec<Candidate>> {
        if !self.configured() || title.trim().is_empty() {
            return Ok(Vec::new());
        }
        let (_, language, _) = self.snapshot_state();
        let cache_key = format!("{kind:?}|{language}|{title}|{}", year.unwrap_or(0));
        if let Some(hit) = self.cached_search(&cache_key) {
            return Ok(hit);
        }

        let mut params: Vec<(&str, String)> = vec![
            ("query", title.trim().to_string()),
            ("language", language.clone()),
            ("include_adult", "false".to_string()),
        ];
        let path = match kind {
            CandidateKind::Movie => {
                if let Some(y) = year {
                    params.push(("year", y.to_string()));
                }
                "/search/movie"
            }
            CandidateKind::Series => {
                if let Some(y) = year {
                    params.push(("first_air_date_year", y.to_string()));
                }
                "/search/tv"
            }
        };

        let url = self.build_url(path, &params)?;
        let body = self.get(url).await?;
        let parsed: SearchResponse = serde_json::from_value(body)
            .map_err(|_| DomainError::Unavailable("tmdb search schema".into()))?;
        let candidates: Vec<Candidate> = parsed
            .results
            .into_iter()
            .filter_map(|item| map_search_item(item, kind))
            .take(20)
            .collect();
        self.cache_search(cache_key, candidates.clone());
        Ok(candidates)
    }

    async fn details(
        &self,
        tmdb_id: i64,
        kind: CandidateKind,
    ) -> DomainResult<Option<MetadataDetails>> {
        if !self.configured() {
            return Ok(None);
        }
        if let Some(hit) = self.cached_details(tmdb_id) {
            return Ok(Some(hit));
        }
        let (_, language, _) = self.snapshot_state();
        let path = match kind {
            CandidateKind::Movie => format!("/movie/{tmdb_id}"),
            CandidateKind::Series => format!("/tv/{tmdb_id}"),
        };
        let url = self.build_url(&path, &[("language", language)])?;
        let body = match self.get(url).await {
            Ok(body) => body,
            Err(DomainError::NotFound(_)) => return Ok(None),
            Err(err) => return Err(err),
        };
        let parsed: DetailsResponse = serde_json::from_value(body)
            .map_err(|_| DomainError::Unavailable("tmdb details schema".into()))?;
        let details = map_details(parsed, kind);
        if details.title.is_empty() {
            return Ok(None);
        }
        self.cache_details(tmdb_id, details.clone());
        Ok(Some(details))
    }

    fn status(&self) -> TmdbStatus {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        let circuit_open = guard.circuit_open_until.map(|u| u > now).unwrap_or(false);
        let token_configured = guard.token.is_some();
        TmdbStatus {
            configured: guard.enabled && token_configured,
            provider: if guard.enabled && token_configured {
                "tmdb".into()
            } else {
                "none".into()
            },
            provider_label: "TMDB".into(),
            token_configured,
            public_available: false,
            language: guard.language.clone(),
            circuit_open,
            retry_at_ms: if circuit_open {
                guard.circuit_open_until
            } else {
                None
            },
            last_error: guard.last_error.clone(),
            image_base_url: if guard.enabled {
                Some(format!("https://{TMDB_IMAGE_HOST}/t/p"))
            } else {
                None
            },
        }
    }

    async fn refresh(&self) -> DomainResult<()> {
        let settings = self.settings.get().await?;
        let token = self
            .credentials
            .get(
                luma_application::settings::TMDB_SERVICE,
                luma_application::settings::TMDB_ACCOUNT,
            )
            .await?
            .filter(|t| !t.trim().is_empty());
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.token = token;
        guard.enabled = settings.tmdb_enabled;
        guard.language = if settings.tmdb_language.trim().is_empty() {
            "zh-CN".into()
        } else {
            settings.tmdb_language.clone()
        };
        if guard.token.is_none() {
            guard.consecutive_failures = 0;
            guard.circuit_open_until = None;
            guard.last_error = None;
        }
        drop(guard);
        self.search_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.details_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luma_domain::settings::AppSettings;
    use std::sync::Mutex as StdMutex;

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

    #[tokio::test]
    async fn unconfigured_adapter_returns_no_candidates() {
        let creds: Arc<dyn CredentialStore> =
            Arc::new(crate::credentials::MemoryCredentialStore::default());
        let settings: Arc<dyn SettingsRepo> =
            Arc::new(FakeSettings(StdMutex::new(AppSettings::default())));
        let adapter = TmdbAdapter::new(creds, settings);
        adapter.refresh().await.unwrap();
        assert!(!adapter.status().configured);
        let out = adapter
            .search("The Matrix", Some(1999), CandidateKind::Movie)
            .await
            .unwrap();
        assert!(out.is_empty());
        assert!(adapter
            .details(603, CandidateKind::Movie)
            .await
            .unwrap()
            .is_none());
    }

    #[test]
    fn popularity_prior_is_monotonic() {
        assert!(popularity_prior(Some(0.0)) < popularity_prior(Some(10.0)));
        assert!(popularity_prior(Some(10.0)) < popularity_prior(Some(100.0)));
        assert!(popularity_prior(Some(1e9)) <= 1.0);
    }

    #[test]
    fn details_mapping_extracts_seasons() {
        let raw = DetailsResponse {
            title: None,
            name: Some("示例剧".into()),
            original_title: None,
            original_name: Some("Sample".into()),
            overview: Some("简介".into()),
            release_date: None,
            first_air_date: Some("2019-04-14".into()),
            runtime: None,
            episode_run_time: Some(vec![45]),
            vote_average: Some(8.4),
            genres: Some(vec![Genre {
                name: Some("剧情".into()),
            }]),
            poster_path: Some("/abc.jpg".into()),
            backdrop_path: None,
            seasons: Some(vec![
                Season {
                    season_number: Some(0),
                },
                Season {
                    season_number: Some(1),
                },
                Season {
                    season_number: Some(2),
                },
            ]),
        };
        let d = map_details(raw, CandidateKind::Series);
        assert_eq!(d.title, "示例剧");
        assert_eq!(year_of(&d.release_date), Some(2019));
        assert_eq!(d.seasons, vec![1, 2]);
        assert_eq!(d.vote_average_x10, Some(84));
    }
}
