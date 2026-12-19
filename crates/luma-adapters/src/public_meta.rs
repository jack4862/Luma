//! 免 API Key 的公开元数据源：Cinemeta（电影/剧集）+ TVmaze（剧集回退）。
//!
//! - 无需账号或凭据，直接使用公开 HTTPS 接口；
//! - 对外暴露与 TMDB 适配器一致的 `search/details/status` 语义，由路由层统一选择；
//! - 返回的数值 ID 使用位 51 起的命名空间标记来源，避免与 TMDB ID 冲突，且保持在
//!   JavaScript 安全整数范围（< 2^53）内，前端原样回传不会丢精度；
//! - 每个源独立限速与熔断，Cinemeta 剧集失败时自动回退到 TVmaze；
//! - 所有请求都经过 https 主机白名单校验。

use async_trait::async_trait;
use luma_application::records::{now_ms, MetadataDetails};
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::scoring::{Candidate, CandidateKind};
use luma_domain::url::{
    validate_https_url, CINEMETA_API_HOST, CINEMETA_IMAGE_HOST, TVMAZE_API_HOST, TVMAZE_IMAGE_HOST,
};
use luma_ipc::TmdbStatus;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use url::Url;

const CINEMETA_BASE: &str = "https://v3-cinemeta.strem.io";
const TVMAZE_BASE: &str = "https://api.tvmaze.com";
const MIN_INTERVAL_CINEMETA_MS: i64 = 300;
const MIN_INTERVAL_TVMAZE_MS: i64 = 550;
const SEARCH_TTL_MS: i64 = 10 * 60 * 1000;
const DETAILS_TTL_MS: i64 = 60 * 60 * 1000;
const CACHE_LIMIT: usize = 256;
const CIRCUIT_THRESHOLD: u32 = 4;

// 位 51 起为命名空间标记：tag=1（TVmaze）、tag=2（Cinemeta/IMDb）。
// 最大值约 4.5e15 + 载荷，小于 JS Number.MAX_SAFE_INTEGER（9.007e15），前端不会丢精度。
const NAMESPACE_SHIFT: u32 = 51;
const NS_TVMAZE_TAG: i64 = 1;
const NS_CINEMETA_TAG: i64 = 2;
const NS_TVMAZE: i64 = NS_TVMAZE_TAG << NAMESPACE_SHIFT;
const NS_CINEMETA: i64 = NS_CINEMETA_TAG << NAMESPACE_SHIFT;
const PAYLOAD_LIMIT: i64 = 1i64 << NAMESPACE_SHIFT;
const PAYLOAD_MASK: i64 = PAYLOAD_LIMIT - 1;

fn tag_of(id: i64) -> i64 {
    (id >> NAMESPACE_SHIFT) & 0x7
}

/// 剧集（TVmaze show id）命名空间编码。
pub fn encode_tvmaze_id(raw: i64) -> Option<i64> {
    if raw <= 0 || raw >= PAYLOAD_LIMIT {
        return None;
    }
    Some(NS_TVMAZE | raw)
}

pub fn decode_tvmaze_id(id: i64) -> Option<i64> {
    if tag_of(id) == NS_TVMAZE_TAG {
        Some(id & PAYLOAD_MASK)
    } else {
        None
    }
}

/// 电影/剧集（IMDb `tt` 编号）命名空间编码；解码时固定补齐 7 位数字。
pub fn encode_imdb_id(imdb: &str) -> Option<i64> {
    let trimmed = imdb.trim();
    let digits = trimmed.strip_prefix("tt")?;
    if digits.len() < 7 || digits.len() > 9 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let num: i64 = digits.parse().ok()?;
    if num <= 0 || num >= PAYLOAD_LIMIT {
        return None;
    }
    Some(NS_CINEMETA | num)
}

pub fn decode_imdb_id(id: i64) -> Option<String> {
    if tag_of(id) != NS_CINEMETA_TAG {
        return None;
    }
    let num = id & PAYLOAD_MASK;
    if num <= 0 {
        return None;
    }
    Some(format!("tt{num:07}"))
}

/// 是否为公开源命名空间下的 ID（TMDB ID 的命名空间位为 0）。
pub fn is_public_id(id: i64) -> bool {
    matches!(tag_of(id), NS_TVMAZE_TAG | NS_CINEMETA_TAG)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Cinemeta,
    Tvmaze,
}

impl Source {
    fn label(self) -> &'static str {
        match self {
            Source::Cinemeta => "cinemeta",
            Source::Tvmaze => "tvmaze",
        }
    }

    fn min_interval_ms(self) -> i64 {
        match self {
            Source::Cinemeta => MIN_INTERVAL_CINEMETA_MS,
            Source::Tvmaze => MIN_INTERVAL_TVMAZE_MS,
        }
    }
}

#[derive(Default)]
struct EndpointState {
    consecutive_failures: u32,
    circuit_open_until: Option<i64>,
    next_request_at: i64,
    last_error: Option<String>,
}

struct PublicState {
    enabled: bool,
    cinemeta: EndpointState,
    tvmaze: EndpointState,
}

#[derive(Debug, Clone, Default)]
pub struct PublicStatus {
    pub available: bool,
    pub circuit_open: bool,
    pub retry_at_ms: Option<i64>,
    pub last_error: Option<String>,
}

struct CacheEntry<T> {
    expires_at: i64,
    value: T,
}

pub struct PublicMetaAdapter {
    http: reqwest::Client,
    state: Arc<Mutex<PublicState>>,
    search_cache: Arc<Mutex<HashMap<String, CacheEntry<Vec<Candidate>>>>>,
    details_cache: Arc<Mutex<HashMap<i64, CacheEntry<MetadataDetails>>>>,
}

impl PublicMetaAdapter {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .user_agent(concat!("Luma/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self {
            http,
            state: Arc::new(Mutex::new(PublicState {
                enabled: true,
                cinemeta: EndpointState::default(),
                tvmaze: EndpointState::default(),
            })),
            search_cache: Arc::new(Mutex::new(HashMap::new())),
            details_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.enabled = enabled;
    }

    pub fn is_enabled(&self) -> bool {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).enabled
    }

    pub fn status(&self) -> PublicStatus {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        let c_open = guard.cinemeta.circuit_open_until.filter(|u| *u > now);
        let t_open = guard.tvmaze.circuit_open_until.filter(|u| *u > now);
        // 仅当两个源都熔断时才对外报告整体不可用；单源故障由另一源兜底。
        let (circuit_open, retry_at_ms) = match (c_open, t_open) {
            (Some(c), Some(t)) => (true, Some(c.max(t))),
            _ => (false, None),
        };
        PublicStatus {
            available: guard.enabled,
            circuit_open,
            retry_at_ms,
            last_error: guard
                .cinemeta
                .last_error
                .clone()
                .or_else(|| guard.tvmaze.last_error.clone()),
        }
    }

    fn endpoint(state: &mut PublicState, source: Source) -> &mut EndpointState {
        match source {
            Source::Cinemeta => &mut state.cinemeta,
            Source::Tvmaze => &mut state.tvmaze,
        }
    }

    fn source_circuit_retry_at(&self, source: Source) -> Option<i64> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        let endpoint = Self::endpoint(&mut guard, source);
        match endpoint.circuit_open_until {
            Some(until) if until > now => Some(until),
            _ => None,
        }
    }

    fn record_success(&self, source: Source) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let endpoint = Self::endpoint(&mut guard, source);
        endpoint.consecutive_failures = 0;
        endpoint.circuit_open_until = None;
        endpoint.last_error = None;
    }

    fn record_failure(&self, source: Source, err: &DomainError) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let endpoint = Self::endpoint(&mut guard, source);
        endpoint.last_error = Some(err.code().as_str().to_string());
        if !err.retryable() {
            return;
        }
        endpoint.consecutive_failures = endpoint.consecutive_failures.saturating_add(1);
        if endpoint.consecutive_failures >= CIRCUIT_THRESHOLD {
            let extra = endpoint.consecutive_failures - CIRCUIT_THRESHOLD;
            let backoff = 60_000i64.saturating_mul(1i64 << extra.min(5));
            endpoint.circuit_open_until = Some(now_ms() + backoff.min(30 * 60 * 1000));
        }
    }

    async fn wait_rate_limit(&self, source: Source) {
        let wait = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let now = now_ms();
            let endpoint = Self::endpoint(&mut guard, source);
            let wait = (endpoint.next_request_at - now).clamp(0, 2_000);
            endpoint.next_request_at = now + wait + source.min_interval_ms();
            wait
        };
        if wait > 0 {
            tokio::time::sleep(Duration::from_millis(wait as u64)).await;
        }
    }

    async fn get_json(&self, source: Source, url: Url) -> DomainResult<Value> {
        if let Some(retry_at) = self.source_circuit_retry_at(source) {
            return Err(DomainError::RateLimited {
                retry_at_ms: retry_at,
            });
        }
        self.wait_rate_limit(source).await;
        let result = async {
            let response = self.http.get(url).send().await.map_err(|e| {
                if e.is_timeout() {
                    DomainError::Timeout(source.label().into())
                } else {
                    DomainError::Unavailable(format!("{} network", source.label()))
                }
            })?;
            let status = response.status();
            match status.as_u16() {
                200..=299 => {}
                404 => {
                    return Err(DomainError::NotFound(format!(
                        "{} resource",
                        source.label()
                    )))
                }
                429 => {
                    let retry_after = response
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.parse::<i64>().ok())
                        .unwrap_or(5);
                    return Err(DomainError::RateLimited {
                        retry_at_ms: now_ms() + retry_after.max(1) * 1000,
                    });
                }
                500..=599 => {
                    return Err(DomainError::Unavailable(format!(
                        "{} http {status}",
                        source.label()
                    )))
                }
                other => {
                    return Err(DomainError::Invalid(format!(
                        "{} http {other}",
                        source.label()
                    )))
                }
            }
            response
                .json::<Value>()
                .await
                .map_err(|_| DomainError::Unavailable(format!("{} body", source.label())))
        }
        .await;
        match &result {
            Ok(_) => self.record_success(source),
            Err(err) => self.record_failure(source, err),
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

    async fn search_cinemeta(
        &self,
        kind: CandidateKind,
        title: &str,
    ) -> DomainResult<Vec<Candidate>> {
        let kind_segment = match kind {
            CandidateKind::Movie => "movie",
            CandidateKind::Series => "series",
        };
        let url = cinemeta_catalog_url(kind_segment, title)?;
        let body = self.get_json(Source::Cinemeta, url).await?;
        let catalog: CinemetaCatalog = serde_json::from_value(body)
            .map_err(|_| DomainError::Unavailable("cinemeta search schema".into()))?;
        Ok(map_cinemeta_search(catalog, kind))
    }

    async fn search_tvmaze(&self, title: &str) -> DomainResult<Vec<Candidate>> {
        let url = tvmaze_search_url(title)?;
        let body = self.get_json(Source::Tvmaze, url).await?;
        let items: Vec<TvmazeSearchItem> = serde_json::from_value(body)
            .map_err(|_| DomainError::Unavailable("tvmaze search schema".into()))?;
        Ok(map_tvmaze_search(items))
    }

    pub async fn search(
        &self,
        title: &str,
        _year: Option<i32>,
        kind: CandidateKind,
    ) -> DomainResult<Vec<Candidate>> {
        if !self.is_enabled() || title.trim().is_empty() {
            return Ok(Vec::new());
        }
        let cache_key = format!("{:?}|{}", kind, title.trim().to_lowercase());
        if let Some(hit) = self.cached_search(&cache_key) {
            return Ok(hit);
        }
        let candidates = match kind {
            CandidateKind::Movie => self.search_cinemeta(CandidateKind::Movie, title).await?,
            CandidateKind::Series => match self.search_cinemeta(CandidateKind::Series, title).await
            {
                Ok(list) if !list.is_empty() => list,
                Ok(_) => self.search_tvmaze(title).await?,
                Err(err) => {
                    tracing::warn!(error = %err, "Cinemeta 剧集检索失败，回退 TVmaze");
                    self.search_tvmaze(title).await?
                }
            },
        };
        self.cache_search(cache_key, candidates.clone());
        Ok(candidates)
    }

    pub async fn details(
        &self,
        id: i64,
        kind: CandidateKind,
    ) -> DomainResult<Option<MetadataDetails>> {
        if !self.is_enabled() {
            return Ok(None);
        }
        if let Some(hit) = self.cached_details(id) {
            return Ok(Some(hit));
        }
        let details = if let Some(imdb) = decode_imdb_id(id) {
            let kind_segment = match kind {
                CandidateKind::Movie => "movie",
                CandidateKind::Series => "series",
            };
            let url = cinemeta_meta_url(kind_segment, &imdb)?;
            match self.get_json(Source::Cinemeta, url).await {
                Ok(body) => {
                    let parsed: CinemetaMetaResponse = serde_json::from_value(body)
                        .map_err(|_| DomainError::Unavailable("cinemeta meta schema".into()))?;
                    parsed
                        .meta
                        .and_then(|meta| map_cinemeta_meta(meta, kind))
                        .filter(|d| !d.title.is_empty())
                }
                Err(DomainError::NotFound(_)) => None,
                Err(err) => return Err(err),
            }
        } else if let Some(show_id) = decode_tvmaze_id(id) {
            if kind != CandidateKind::Series {
                return Ok(None);
            }
            let url = tvmaze_show_url(show_id)?;
            match self.get_json(Source::Tvmaze, url).await {
                Ok(body) => {
                    let show: TvmazeShow = serde_json::from_value(body)
                        .map_err(|_| DomainError::Unavailable("tvmaze show schema".into()))?;
                    map_tvmaze_details(show)
                }
                Err(DomainError::NotFound(_)) => None,
                Err(err) => return Err(err),
            }
        } else {
            None
        };
        if let Some(d) = &details {
            self.cache_details(id, d.clone());
        }
        Ok(details)
    }
}

impl Default for PublicMetaAdapter {
    fn default() -> Self {
        Self::new()
    }
}

// ── URL 构造 ────────────────────────────────────────────────

fn cinemeta_catalog_url(kind_segment: &str, query: &str) -> DomainResult<Url> {
    let mut url = validate_https_url(CINEMETA_BASE, &[CINEMETA_API_HOST])?;
    let segment = format!("search={}.json", query.trim());
    url.path_segments_mut()
        .map_err(|_| DomainError::UrlRejected("path".into()))?
        .extend(["catalog", kind_segment, "top", segment.as_str()]);
    Ok(url)
}

fn cinemeta_meta_url(kind_segment: &str, imdb: &str) -> DomainResult<Url> {
    let raw = format!("{CINEMETA_BASE}/meta/{kind_segment}/{imdb}.json");
    validate_https_url(&raw, &[CINEMETA_API_HOST])
}

fn tvmaze_search_url(title: &str) -> DomainResult<Url> {
    let mut url = validate_https_url(&format!("{TVMAZE_BASE}/search/shows"), &[TVMAZE_API_HOST])?;
    url.query_pairs_mut().append_pair("q", title.trim());
    Ok(url)
}

fn tvmaze_show_url(show_id: i64) -> DomainResult<Url> {
    let raw = format!("{TVMAZE_BASE}/shows/{show_id}");
    let mut url = validate_https_url(&raw, &[TVMAZE_API_HOST])?;
    url.query_pairs_mut().append_pair("embed[]", "seasons");
    Ok(url)
}

// ── 响应结构 ────────────────────────────────────────────────

fn de_string_opt<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::String(s)) => Some(s),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    })
}

#[derive(Debug, Deserialize)]
struct CinemetaCatalog {
    #[serde(default)]
    metas: Vec<CinemetaCatalogItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CinemetaCatalogItem {
    #[serde(default)]
    id: Option<String>,
    #[serde(rename = "imdb_id", alias = "imdbId", default)]
    imdb_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default, deserialize_with = "de_string_opt")]
    release_info: Option<String>,
    #[serde(default)]
    poster: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CinemetaMetaResponse {
    #[serde(default)]
    meta: Option<CinemetaMeta>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CinemetaMeta {
    #[serde(default)]
    id: Option<String>,
    #[serde(rename = "imdb_id", alias = "imdbId", default)]
    imdb_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default, deserialize_with = "de_string_opt")]
    year: Option<String>,
    #[serde(default, deserialize_with = "de_string_opt")]
    release_info: Option<String>,
    #[serde(default, deserialize_with = "de_string_opt")]
    released: Option<String>,
    #[serde(default, deserialize_with = "de_string_opt")]
    runtime: Option<String>,
    #[serde(default, deserialize_with = "de_string_opt")]
    imdb_rating: Option<String>,
    #[serde(default)]
    genres: Option<Vec<String>>,
    #[serde(default)]
    genre: Option<Vec<String>>,
    #[serde(default)]
    poster: Option<String>,
    #[serde(default)]
    background: Option<String>,
    #[serde(default)]
    videos: Option<Vec<CinemetaVideo>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CinemetaVideo {
    #[serde(default)]
    season: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TvmazeSearchItem {
    #[serde(default)]
    show: Option<TvmazeShow>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TvmazeShow {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    genres: Option<Vec<String>>,
    #[serde(default)]
    premiered: Option<String>,
    #[serde(default)]
    runtime: Option<i32>,
    #[serde(default)]
    average_runtime: Option<i32>,
    #[serde(default)]
    rating: Option<TvmazeRating>,
    #[serde(default)]
    weight: Option<f64>,
    #[serde(default)]
    image: Option<TvmazeImage>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(rename = "_embedded", default)]
    embedded: Option<TvmazeEmbedded>,
}

#[derive(Debug, Deserialize)]
struct TvmazeRating {
    #[serde(default)]
    average: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct TvmazeImage {
    #[serde(default)]
    medium: Option<String>,
    #[serde(default)]
    original: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TvmazeEmbedded {
    #[serde(default)]
    seasons: Vec<TvmazeSeason>,
}

#[derive(Debug, Deserialize)]
struct TvmazeSeason {
    #[serde(default)]
    number: Option<i32>,
}

// ── 映射辅助 ────────────────────────────────────────────────

fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// 从 `2010`、`2008–2013`、`12/22/2021 00:00:00` 等文本中提取第一段 4 位年份数字。
pub fn first_year(text: &str) -> Option<i32> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index].is_ascii_digit() {
            let start = index;
            while index < bytes.len() && bytes[index].is_ascii_digit() {
                index += 1;
            }
            if index - start >= 4 {
                return text[start..start + 4].parse::<i32>().ok();
            }
        } else {
            index += 1;
        }
    }
    None
}

fn parse_runtime_min(raw: &str) -> Option<i32> {
    let digits: String = raw
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<i32>().ok().filter(|v| *v > 0)
}

fn parse_rating(raw: &str) -> Option<i32> {
    let value = raw.trim().parse::<f64>().ok()?;
    if !value.is_finite() || !(0.0..=10.0).contains(&value) {
        return None;
    }
    Some((value * 10.0).round() as i32)
}

fn normalize_release_date(released: Option<&str>, year: Option<i32>) -> Option<String> {
    if let Some(raw) = released.map(str::trim).filter(|s| !s.is_empty()) {
        let bytes = raw.as_bytes();
        if bytes.len() >= 10
            && raw.is_char_boundary(10)
            && bytes[..4].iter().all(u8::is_ascii_digit)
            && bytes[4] == b'-'
            && bytes[5..7].iter().all(u8::is_ascii_digit)
            && bytes[7] == b'-'
            && bytes[8..10].iter().all(u8::is_ascii_digit)
        {
            return Some(raw[..10].to_string());
        }
        if let Some(y) = first_year(raw) {
            return Some(format!("{y}-01-01"));
        }
    }
    year.map(|y| format!("{y}-01-01"))
}

fn valid_imdb(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix("tt")
        .map(|digits| {
            digits.len() >= 7 && digits.len() <= 9 && digits.chars().all(|c| c.is_ascii_digit())
        })
        .unwrap_or(false)
}

fn clean_image_url(raw: &str, hosts: &[&str]) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 400 {
        return None;
    }
    validate_https_url(trimmed, hosts).ok()?;
    Some(trimmed.to_string())
}

fn cinemeta_image_url(segment: &str, imdb: &str, raw: Option<&str>) -> Option<String> {
    let fallback = format!("https://{CINEMETA_IMAGE_HOST}/{segment}/medium/{imdb}/img");
    let candidate = match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(url) => url.replace(
            &format!("/{segment}/small/"),
            &format!("/{segment}/medium/"),
        ),
        None => fallback,
    };
    clean_image_url(&candidate, &[CINEMETA_IMAGE_HOST])
}

fn map_cinemeta_search(catalog: CinemetaCatalog, kind: CandidateKind) -> Vec<Candidate> {
    catalog
        .metas
        .into_iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let title = non_empty(item.name)?;
            let imdb = item
                .imdb_id
                .filter(|s| valid_imdb(s))
                .or_else(|| item.id.filter(|s| valid_imdb(s)))?;
            let tmdb_id = encode_imdb_id(&imdb)?;
            let year = item.release_info.as_deref().and_then(first_year);
            let poster_path = cinemeta_image_url("poster", &imdb, item.poster.as_deref());
            // 目录搜索不含热度字段：用结果顺序做温和的先验（第 1 项最高），不参与硬冲突判定。
            let popularity_prior = (0.65 - index as f64 * 0.02).clamp(0.2, 0.65);
            Some(Candidate {
                tmdb_id,
                kind,
                title,
                original_title: None,
                year,
                popularity_prior,
                seasons: Vec::new(),
                poster_path,
                overview: None,
            })
        })
        .take(20)
        .collect()
}

fn map_cinemeta_meta(meta: CinemetaMeta, kind: CandidateKind) -> Option<MetadataDetails> {
    let title = non_empty(meta.name)?;
    let year = first_year(meta.year.as_deref().unwrap_or(""))
        .or_else(|| first_year(meta.release_info.as_deref().unwrap_or("")))
        .or_else(|| meta.released.as_deref().and_then(first_year));
    let release_date = normalize_release_date(meta.released.as_deref(), year);
    let imdb = meta
        .imdb_id
        .filter(|s| valid_imdb(s))
        .or_else(|| meta.id.filter(|s| valid_imdb(s)));
    let poster_path = imdb
        .as_deref()
        .and_then(|id| cinemeta_image_url("poster", id, meta.poster.as_deref()));
    let backdrop_path = imdb
        .as_deref()
        .and_then(|id| cinemeta_image_url("background", id, meta.background.as_deref()));
    let mut genres = meta.genres.unwrap_or_default();
    if genres.is_empty() {
        genres = meta.genre.unwrap_or_default();
    }
    genres.retain(|g| !g.trim().is_empty());
    let seasons = if kind == CandidateKind::Series {
        let mut seasons: Vec<i32> = meta
            .videos
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| v.season)
            .filter(|n| *n > 0)
            .collect();
        seasons.sort_unstable();
        seasons.dedup();
        seasons
    } else {
        Vec::new()
    };
    Some(MetadataDetails {
        title,
        original_title: None,
        overview: non_empty(meta.description),
        release_date,
        runtime_min: meta.runtime.as_deref().and_then(parse_runtime_min),
        vote_average_x10: meta.imdb_rating.as_deref().and_then(parse_rating),
        genres,
        poster_path,
        backdrop_path,
        seasons,
        dominant_color: None,
    })
}

fn map_tvmaze_search(items: Vec<TvmazeSearchItem>) -> Vec<Candidate> {
    items
        .into_iter()
        .filter_map(|item| {
            let show = item.show?;
            let tmdb_id = encode_tvmaze_id(show.id)?;
            let title = non_empty(show.name)?;
            let year = show.premiered.as_deref().and_then(first_year);
            let popularity_prior = (show.weight.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0);
            let poster_path = show
                .image
                .as_ref()
                .and_then(|image| image.original.clone().or_else(|| image.medium.clone()))
                .and_then(|raw| clean_image_url(&raw, &[TVMAZE_IMAGE_HOST]));
            let overview = show
                .summary
                .as_deref()
                .map(strip_html)
                .map(|text| text.trim().to_string())
                .filter(|text| !text.is_empty());
            Some(Candidate {
                tmdb_id,
                kind: CandidateKind::Series,
                title,
                original_title: None,
                year,
                popularity_prior,
                seasons: Vec::new(),
                poster_path,
                overview,
            })
        })
        .take(20)
        .collect()
}

fn map_tvmaze_details(show: TvmazeShow) -> Option<MetadataDetails> {
    let title = non_empty(show.name)?;
    let mut seasons: Vec<i32> = show
        .embedded
        .map(|embedded| {
            embedded
                .seasons
                .into_iter()
                .filter_map(|season| season.number)
                .filter(|n| *n > 0)
                .collect()
        })
        .unwrap_or_default();
    seasons.sort_unstable();
    seasons.dedup();
    let poster_path = show
        .image
        .and_then(|image| image.original.or(image.medium))
        .and_then(|raw| clean_image_url(&raw, &[TVMAZE_IMAGE_HOST]));
    let overview = show.summary.map(|summary| strip_html(&summary));
    let overview = non_empty(overview);
    let premiered = show.premiered.clone();
    let year = premiered.as_deref().and_then(first_year);
    let release_date = normalize_release_date(premiered.as_deref(), year);
    let runtime_min = show.average_runtime.or(show.runtime).filter(|v| *v > 0);
    let vote_average_x10 = show
        .rating
        .and_then(|rating| rating.average)
        .filter(|v| v.is_finite() && (0.0..=10.0).contains(v))
        .map(|v| (v * 10.0).round() as i32);
    Some(MetadataDetails {
        title,
        original_title: None,
        overview,
        release_date,
        runtime_min,
        vote_average_x10,
        genres: show
            .genres
            .unwrap_or_default()
            .into_iter()
            .filter(|g| !g.trim().is_empty())
            .collect(),
        poster_path,
        backdrop_path: None,
        seasons,
        dominant_color: None,
    })
}

fn decode_entity(entity: &str) -> Option<char> {
    match entity.to_ascii_lowercase().as_str() {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" | "#39" | "#x27" => Some('\''),
        "nbsp" => Some(' '),
        "ndash" => Some('–'),
        "mdash" => Some('—'),
        "hellip" => Some('…'),
        _ => {
            if let Some(hex) = entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
            {
                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
            } else if let Some(dec) = entity.strip_prefix('#') {
                dec.parse::<u32>().ok().and_then(char::from_u32)
            } else {
                None
            }
        }
    }
}

/// 去除 TVmaze 摘要中的 HTML 标签并解码常见实体，压缩连续空白。
pub fn strip_html(input: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_tag {
            if ch == '>' {
                in_tag = false;
            }
            continue;
        }
        match ch {
            '<' => in_tag = true,
            '&' => {
                let mut entity = String::new();
                while let Some(next) = chars.peek().copied() {
                    if next == ';' || entity.len() >= 10 {
                        break;
                    }
                    entity.push(next);
                    chars.next();
                }
                if chars.peek() == Some(&';') {
                    chars.next();
                }
                match decode_entity(&entity) {
                    Some(decoded) => out.push(decoded),
                    None => {
                        out.push('&');
                        out.push_str(&entity);
                    }
                }
            }
            _ => out.push(ch),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ── 与路由层一致的适配器入口（供测试/直连使用） ────────────────

#[async_trait]
impl luma_application::ports::MetadataPort for PublicMetaAdapter {
    async fn search(
        &self,
        title: &str,
        year: Option<i32>,
        kind: CandidateKind,
    ) -> DomainResult<Vec<Candidate>> {
        PublicMetaAdapter::search(self, title, year, kind).await
    }

    async fn details(&self, id: i64, kind: CandidateKind) -> DomainResult<Option<MetadataDetails>> {
        PublicMetaAdapter::details(self, id, kind).await
    }

    fn status(&self) -> TmdbStatus {
        let status = PublicMetaAdapter::status(self);
        TmdbStatus {
            configured: status.available,
            provider: if status.available {
                "public".into()
            } else {
                "none".into()
            },
            provider_label: "免费公开源（Cinemeta + TVmaze）".into(),
            token_configured: false,
            public_available: status.available,
            language: "en".into(),
            circuit_open: status.circuit_open,
            retry_at_ms: status.retry_at_ms,
            last_error: status.last_error,
            image_base_url: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOVIE_SEARCH: &str =
        include_str!("../tests/fixtures/public_meta/cinemeta_movie_search.json");
    const SERIES_SEARCH: &str =
        include_str!("../tests/fixtures/public_meta/cinemeta_series_search.json");
    const MOVIE_META: &str = include_str!("../tests/fixtures/public_meta/cinemeta_movie_meta.json");
    const SERIES_META: &str =
        include_str!("../tests/fixtures/public_meta/cinemeta_series_meta.json");
    const TVMAZE_SEARCH: &str = include_str!("../tests/fixtures/public_meta/tvmaze_search.json");
    const TVMAZE_SHOW: &str = include_str!("../tests/fixtures/public_meta/tvmaze_show.json");

    #[test]
    fn namespaced_ids_roundtrip_and_do_not_collide_with_tmdb() {
        let imdb = encode_imdb_id("tt0133093").unwrap();
        assert_ne!(imdb, 603);
        assert!(is_public_id(imdb));
        assert_eq!(decode_imdb_id(imdb).as_deref(), Some("tt0133093"));
        assert!(!is_public_id(603));
        assert_eq!(decode_imdb_id(603), None);

        let show = encode_tvmaze_id(169).unwrap();
        assert!(is_public_id(show));
        assert_eq!(decode_tvmaze_id(show), Some(169));
        assert_eq!(decode_tvmaze_id(imdb), None);

        assert!(encode_imdb_id("nm0000123").is_none());
        assert!(encode_imdb_id("tt123").is_none());
        assert!(encode_tvmaze_id(0).is_none());
        assert!(encode_tvmaze_id(-1).is_none());
    }

    #[test]
    fn namespaced_ids_stay_within_js_safe_integer_range() {
        // 前端以 JSON number 传递 tmdbId：必须 ≤ 2^53-1，否则回传 match_confirm 会丢失低位。
        const JS_MAX_SAFE: i64 = 9_007_199_254_740_991;
        const {
            assert!(NS_CINEMETA < JS_MAX_SAFE && NS_TVMAZE < JS_MAX_SAFE);
        }
        let imdb = encode_imdb_id("tt999999999").unwrap();
        let show = encode_tvmaze_id(999_999_999).unwrap();
        assert!(imdb <= JS_MAX_SAFE, "imdb id {imdb} 超出 JS 安全整数");
        assert!(show <= JS_MAX_SAFE, "tvmaze id {show} 超出 JS 安全整数");
        assert_eq!(decode_imdb_id(imdb).as_deref(), Some("tt999999999"));
        assert_eq!(decode_tvmaze_id(show), Some(999_999_999));
    }

    #[test]
    fn maps_cinemeta_movie_search() {
        let catalog: CinemetaCatalog = serde_json::from_str(MOVIE_SEARCH).unwrap();
        let out = map_cinemeta_search(catalog, CandidateKind::Movie);
        assert_eq!(out.len(), 5);
        assert_eq!(out[0].title, "The Matrix");
        assert_eq!(out[0].year, Some(1999));
        assert_eq!(out[0].kind, CandidateKind::Movie);
        assert_eq!(out[0].tmdb_id, encode_imdb_id("tt0133093").unwrap());
        assert!(out[0].original_title.is_none());
        assert!(out[0].popularity_prior > out[1].popularity_prior);
        assert_eq!(out[1].year, Some(2021));
    }

    #[test]
    fn maps_cinemeta_movie_details() {
        let parsed: CinemetaMetaResponse = serde_json::from_str(MOVIE_META).unwrap();
        let d = map_cinemeta_meta(parsed.meta.unwrap(), CandidateKind::Movie).unwrap();
        assert_eq!(d.title, "The Matrix");
        assert_eq!(d.release_date.as_deref(), Some("1999-03-31"));
        assert_eq!(d.runtime_min, Some(136));
        assert_eq!(d.vote_average_x10, Some(87));
        assert!(d.genres.contains(&"Sci-Fi".to_string()));
        assert_eq!(
            d.poster_path.as_deref(),
            Some("https://images.metahub.space/poster/medium/tt0133093/img")
        );
        assert_eq!(
            d.backdrop_path.as_deref(),
            Some("https://images.metahub.space/background/medium/tt0133093/img")
        );
        assert!(d.seasons.is_empty());
        assert!(d
            .overview
            .as_deref()
            .unwrap_or("")
            .contains("computer hacker"));
    }

    #[test]
    fn maps_cinemeta_series_details_and_seasons() {
        let parsed: CinemetaMetaResponse = serde_json::from_str(SERIES_META).unwrap();
        let d = map_cinemeta_meta(parsed.meta.unwrap(), CandidateKind::Series).unwrap();
        assert_eq!(d.title, "Breaking Bad");
        assert_eq!(d.seasons, vec![1, 2, 3, 4, 5]);
        assert_eq!(d.vote_average_x10, Some(95));
        assert_eq!(d.runtime_min, Some(49));
        assert_eq!(
            first_year(&d.release_date.clone().unwrap_or_default()),
            Some(2008)
        );
        assert!(d
            .poster_path
            .as_deref()
            .unwrap()
            .contains("/poster/medium/tt0903747/img"));
        assert!(d.backdrop_path.is_some());
    }

    #[test]
    fn maps_cinemeta_series_search() {
        let catalog: CinemetaCatalog = serde_json::from_str(SERIES_SEARCH).unwrap();
        let out = map_cinemeta_search(catalog, CandidateKind::Series);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].title, "Breaking Bad");
        assert_eq!(out[0].year, Some(2008));
        assert_eq!(out[0].kind, CandidateKind::Series);
        assert_eq!(out[0].tmdb_id, encode_imdb_id("tt0903747").unwrap());
    }

    #[test]
    fn maps_tvmaze_search_as_fallback() {
        let items: Vec<TvmazeSearchItem> = serde_json::from_str(TVMAZE_SEARCH).unwrap();
        let out = map_tvmaze_search(items);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].title, "Breaking Bad");
        assert_eq!(out[0].year, Some(2008));
        assert_eq!(out[0].tmdb_id, encode_tvmaze_id(169).unwrap());
        assert!(out[0].popularity_prior > 0.9);
        assert_eq!(out[1].title, "Breaking Bad: Original Minisodes");
        assert_eq!(out[1].year, Some(2009));
    }

    #[test]
    fn maps_tvmaze_details_with_seasons_and_clean_summary() {
        let show: TvmazeShow = serde_json::from_str(TVMAZE_SHOW).unwrap();
        let d = map_tvmaze_details(show).unwrap();
        assert_eq!(d.title, "Breaking Bad");
        assert_eq!(d.seasons, vec![1, 2, 3, 4, 5]);
        assert_eq!(d.vote_average_x10, Some(92));
        assert_eq!(d.runtime_min, Some(60));
        assert_eq!(d.release_date.as_deref(), Some("2008-01-20"));
        assert!(d
            .poster_path
            .as_deref()
            .unwrap()
            .starts_with("https://static.tvmaze.com/"));
        assert!(!d.overview.unwrap_or_default().contains('<'));
        assert!(d.backdrop_path.is_none());
    }

    #[test]
    fn strips_html_tags_and_entities() {
        assert_eq!(
            strip_html("<p><b>Hello</b> &amp; world &nbsp;— test</p>"),
            "Hello & world — test"
        );
        assert_eq!(strip_html("a &lt; b &#39;quoted&#x27;"), "a < b 'quoted'");
        assert_eq!(strip_html("plain   text\nhere"), "plain text here");
    }

    #[test]
    fn parses_years_from_varied_formats() {
        assert_eq!(first_year("2008–2013"), Some(2008));
        assert_eq!(first_year("12/22/2021 00:00:00"), Some(2021));
        assert_eq!(first_year("1999-03-31T00:00:00.000Z"), Some(1999));
        assert_eq!(first_year("2010"), Some(2010));
        assert_eq!(first_year("N/A"), None);
        assert_eq!(parse_runtime_min("148 min"), Some(148));
        assert_eq!(parse_rating("8.7"), Some(87));
        assert_eq!(parse_rating("11"), None);
    }

    #[test]
    fn builds_allowlisted_urls_with_encoded_query() {
        let url = cinemeta_catalog_url("movie", "Breaking Bad").unwrap();
        assert_eq!(url.host_str(), Some(CINEMETA_API_HOST));
        assert_eq!(url.scheme(), "https");
        assert!(
            url.as_str().contains("search=Breaking%20Bad.json"),
            "实际 URL：{url}"
        );
        let series = cinemeta_catalog_url("series", "绝命毒师").unwrap();
        assert!(series
            .as_str()
            .contains("%E7%BB%9D%E5%91%BD%E6%AF%92%E5%B8%88"));
        let meta = cinemeta_meta_url("series", "tt0903747").unwrap();
        assert_eq!(
            meta.as_str(),
            "https://v3-cinemeta.strem.io/meta/series/tt0903747.json"
        );
        let search = tvmaze_search_url("breaking bad").unwrap();
        assert_eq!(search.host_str(), Some(TVMAZE_API_HOST));
        assert!(search.query().unwrap().contains("q=breaking+bad"));
        let show = tvmaze_show_url(169).unwrap();
        assert!(show.as_str().contains("/shows/169?"));
        assert!(show.as_str().contains("embed%5B%5D=seasons"));
    }

    #[test]
    fn rejects_untrusted_cinemeta_image_urls() {
        // 非白名单主机不会写入图片字段；缺失时回退到标准图片地址。
        let meta = CinemetaMeta {
            id: Some("tt0133093".into()),
            imdb_id: None,
            name: Some("The Matrix".into()),
            description: None,
            year: None,
            release_info: Some("1999".into()),
            released: None,
            runtime: None,
            imdb_rating: None,
            genres: None,
            genre: None,
            poster: Some("https://evil.example.com/poster.jpg".into()),
            background: None,
            videos: None,
        };
        let d = map_cinemeta_meta(meta, CandidateKind::Movie).unwrap();
        assert!(d.poster_path.is_none());
        assert_eq!(
            d.backdrop_path.as_deref(),
            Some("https://images.metahub.space/background/medium/tt0133093/img")
        );
    }

    #[tokio::test]
    async fn disabled_adapter_returns_empty_without_network() {
        let adapter = PublicMetaAdapter::new();
        adapter.set_enabled(false);
        assert!(!adapter.status().available);
        assert!(adapter
            .search("The Matrix", Some(1999), CandidateKind::Movie)
            .await
            .unwrap()
            .is_empty());
        assert!(adapter
            .details(encode_tvmaze_id(169).unwrap(), CandidateKind::Series)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    #[ignore = "需要外网：实时验证 Cinemeta 与 TVmaze 公开源可用"]
    async fn live_public_sources_respond() {
        let adapter = PublicMetaAdapter::new();
        adapter.set_enabled(true);

        let movies = adapter
            .search("The Matrix", Some(1999), CandidateKind::Movie)
            .await
            .expect("Cinemeta 电影检索应成功");
        let matrix = movies
            .iter()
            .find(|c| c.title == "The Matrix" && c.year == Some(1999))
            .expect("应返回 The Matrix (1999)");
        let movie_details = adapter
            .details(matrix.tmdb_id, CandidateKind::Movie)
            .await
            .expect("Cinemeta 电影详情应成功")
            .expect("应有电影详情");
        assert!(!movie_details.title.is_empty());
        assert!(movie_details.poster_path.is_some());

        let shows = adapter
            .search("Breaking Bad", None, CandidateKind::Series)
            .await
            .expect("剧集检索应成功");
        let breaking = shows
            .iter()
            .find(|c| c.title == "Breaking Bad" && c.year == Some(2008))
            .expect("应返回 Breaking Bad (2008)");
        let series_details = adapter
            .details(breaking.tmdb_id, CandidateKind::Series)
            .await
            .expect("剧集详情应成功")
            .expect("应有剧集详情");
        assert!(series_details.seasons.contains(&1), "应包含第 1 季");

        // TVmaze 独立验证：直接按 TVmaze 命名空间 ID（169 = Breaking Bad）读取详情。
        let tvmaze_details = adapter
            .details(encode_tvmaze_id(169).unwrap(), CandidateKind::Series)
            .await
            .expect("TVmaze 详情应成功")
            .expect("应有 TVmaze 剧集详情");
        assert_eq!(tvmaze_details.title, "Breaking Bad");
        assert!(tvmaze_details.seasons.contains(&1));
        assert!(tvmaze_details.poster_path.is_some());

        // 回退路径：让 Cinemeta 熔断后，剧集检索应自动回退到 TVmaze 候选（ID 带 TVmaze 命名空间）。
        let fallback = PublicMetaAdapter::new();
        for _ in 0..CIRCUIT_THRESHOLD {
            fallback.record_failure(Source::Cinemeta, &DomainError::Unavailable("test".into()));
        }
        let tv_fallback = fallback
            .search("Breaking Bad", None, CandidateKind::Series)
            .await
            .expect("Cinemeta 熔断后应由 TVmaze 兜底");
        assert!(!tv_fallback.is_empty());
        assert!(tv_fallback.iter().any(|c| c.title == "Breaking Bad"));
        assert!(tv_fallback
            .iter()
            .all(|c| decode_tvmaze_id(c.tmdb_id).is_some()));
    }
}
