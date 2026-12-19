//! 图片缓存：按不透明 cache key 落盘，协议层只按 key 解析本地相对路径。
//!
//! - 下载地址必须通过 https + 主机白名单校验；
//! - TMDB 路径与尺寸都做白名单校验，杜绝路径穿越与任意 URL 拼接；
//! - 超过容量时按最近访问时间淘汰。

use crate::tmdb::TMDB_IMAGE_HOST;
use async_trait::async_trait;
use luma_application::ports::{ImagePort, SettingsRepo};
use luma_application::records::{image_cache_key, ImageState};
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::url::{validate_https_url, CINEMETA_IMAGE_HOST, TVMAZE_IMAGE_HOST};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

const IMAGE_BASE: &str = "https://image.tmdb.org/t/p";
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
const EXTENSIONS: [&str; 3] = ["jpg", "png", "webp"];
const ALLOWED_SIZES: [&str; 8] = [
    "w92", "w154", "w185", "w342", "w500", "w780", "w1280", "original",
];

pub struct ImageCacheAdapter {
    http: reqwest::Client,
    root: PathBuf,
    settings: Arc<dyn SettingsRepo>,
    inflight: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
}

impl ImageCacheAdapter {
    pub fn new(root: impl Into<PathBuf>, settings: Arc<dyn SettingsRepo>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(concat!("Luma/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self {
            http,
            root: root.into(),
            settings,
            inflight: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn images_dir(&self) -> PathBuf {
        self.root.join("images")
    }

    fn key_lock(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut guard = self.inflight.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .entry(key.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    fn relative_for(key: &str, ext: &str) -> String {
        format!("images/{key}.{ext}")
    }

    fn find_existing(&self, key: &str) -> Option<(PathBuf, String)> {
        for ext in EXTENSIONS {
            let rel = Self::relative_for(key, ext);
            let path = self.root.join(&rel);
            if path.is_file() {
                return Some((path, rel));
            }
        }
        None
    }

    async fn evict_if_needed(&self, keep: &str) {
        let settings = match self.settings.get().await {
            Ok(s) => s,
            Err(_) => return,
        };
        let dir = self.images_dir();
        let keep = keep.to_string();
        let max_bytes = settings.image_cache_max_bytes.max(0) as u64;
        let max_items = settings.image_cache_max_items.max(0) as usize;
        let _ = tokio::task::spawn_blocking(move || {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                return;
            };
            let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
            let mut total = 0u64;
            for entry in entries.flatten() {
                let Ok(meta) = entry.metadata() else { continue };
                if !meta.is_file() {
                    continue;
                }
                let path = entry.path();
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if name.starts_with(&keep) {
                    continue;
                }
                let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                total += meta.len();
                files.push((path, meta.len(), modified));
            }
            if files.len() <= max_items && total <= max_bytes {
                return;
            }
            files.sort_by_key(|(_, _, modified)| *modified);
            let mut count = files.len();
            for (path, size, _) in files {
                if count <= max_items && total <= max_bytes {
                    break;
                }
                if std::fs::remove_file(&path).is_ok() {
                    total = total.saturating_sub(size);
                    count = count.saturating_sub(1);
                }
            }
        })
        .await;
    }
}

fn valid_tmdb_path(path: &str) -> bool {
    if !path.starts_with('/') || path.len() > 200 || path.contains("..") || path.contains("//") {
        return false;
    }
    path[1..]
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
}

fn valid_key(key: &str) -> bool {
    key.len() == 32
        && key
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

/// 图片引用：TMDB 相对路径，或免费公开源（Cinemeta/TVmaze）的绝对 HTTPS 图片地址。
fn valid_image_source(source: &str) -> bool {
    if source.starts_with("https://") {
        if source.len() > 400 || source.chars().any(char::is_whitespace) {
            return false;
        }
        validate_https_url(source, &[CINEMETA_IMAGE_HOST, TVMAZE_IMAGE_HOST]).is_ok()
    } else {
        valid_tmdb_path(source)
    }
}

fn choose_extension(source: &str, content_type: &str) -> &'static str {
    if content_type.contains("image/webp") {
        "webp"
    } else if content_type.contains("image/png") {
        "png"
    } else if content_type.contains("image/jpeg") {
        "jpg"
    } else {
        extension_of(source)
    }
}

fn extension_of(tmdb_path: &str) -> &'static str {
    let lower = tmdb_path.to_lowercase();
    if lower.ends_with(".png") {
        "png"
    } else if lower.ends_with(".webp") {
        "webp"
    } else {
        "jpg"
    }
}

#[async_trait]
impl ImagePort for ImageCacheAdapter {
    async fn request(&self, tmdb_path: &str, size: &str) -> DomainResult<ImageState> {
        if !valid_image_source(tmdb_path) || !ALLOWED_SIZES.contains(&size) {
            return Err(DomainError::PathRejected);
        }
        let key = image_cache_key(tmdb_path, size);
        if let Some((path, rel)) = self.find_existing(&key) {
            touch_path(&path);
            return Ok(ImageState::Ready { relative_path: rel });
        }

        let lock = self.key_lock(&key);
        let _guard = lock.lock().await;
        if let Some((path, rel)) = self.find_existing(&key) {
            touch_path(&path);
            return Ok(ImageState::Ready { relative_path: rel });
        }

        let (raw, hosts): (String, &[&str]) = if tmdb_path.starts_with("https://") {
            (
                tmdb_path.to_string(),
                &[CINEMETA_IMAGE_HOST, TVMAZE_IMAGE_HOST] as &[&str],
            )
        } else {
            (
                format!("{IMAGE_BASE}/{size}{tmdb_path}"),
                &[TMDB_IMAGE_HOST] as &[&str],
            )
        };
        let url = match validate_https_url(&raw, hosts) {
            Ok(url) => url,
            Err(_) => return Ok(ImageState::Failed),
        };

        let response = match self.http.get(url).send().await {
            Ok(response) => response,
            // 网络错误与超时都属于“稍后重试”，不把缓存永久标记为失败。
            Err(_) => return Ok(ImageState::Pending),
        };
        let status = response.status();
        if status.as_u16() == 404 {
            return Ok(ImageState::Failed);
        }
        if status.as_u16() == 429 || status.is_server_error() {
            return Ok(ImageState::Pending);
        }
        if !status.is_success() {
            return Ok(ImageState::Failed);
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_lowercase();
        if !content_type.starts_with("image/") {
            return Ok(ImageState::Failed);
        }
        if let Some(len) = response.content_length() {
            if len > MAX_FILE_BYTES {
                return Ok(ImageState::Failed);
            }
        }

        let bytes = match response.bytes().await {
            Ok(bytes) => bytes,
            Err(_) => return Ok(ImageState::Pending),
        };
        if bytes.is_empty() || bytes.len() as u64 > MAX_FILE_BYTES {
            return Ok(ImageState::Failed);
        }

        let dir = self.images_dir();
        let ext = choose_extension(tmdb_path, &content_type);
        let rel = ImageCacheAdapter::relative_for(&key, ext);
        let final_path = self.root.join(&rel);
        let tmp_path = dir.join(format!("{key}.part"));
        let write = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            std::fs::create_dir_all(&dir)?;
            std::fs::write(&tmp_path, &bytes)?;
            std::fs::rename(&tmp_path, &final_path)?;
            Ok(())
        })
        .await;
        match write {
            Ok(Ok(())) => {}
            _ => return Err(DomainError::Storage("图片写入失败".into())),
        }

        self.evict_if_needed(&key).await;
        Ok(ImageState::Ready { relative_path: rel })
    }

    async fn resolve(&self, cache_key: &str) -> DomainResult<Option<String>> {
        if !valid_key(cache_key) {
            return Err(DomainError::PathRejected);
        }
        Ok(self.find_existing(cache_key).map(|(_, rel)| rel))
    }

    async fn touch(&self, cache_key: &str) -> DomainResult<()> {
        if !valid_key(cache_key) {
            return Err(DomainError::PathRejected);
        }
        if let Some((path, _)) = self.find_existing(cache_key) {
            touch_path(&path);
        }
        Ok(())
    }
}

fn touch_path(path: &Path) {
    if let Ok(file) = std::fs::File::options().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

/// 供协议层使用：按魔数判断图片类型。
pub fn sniff_content_type(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        "image/png"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else {
        "application/octet-stream"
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

    fn adapter(root: &Path) -> ImageCacheAdapter {
        ImageCacheAdapter::new(
            root.to_path_buf(),
            Arc::new(FakeSettings(StdMutex::new(AppSettings::default()))),
        )
    }

    #[test]
    fn rejects_traversal_and_unknown_sizes() {
        assert!(!valid_tmdb_path("../../etc/passwd"));
        assert!(!valid_tmdb_path("/a//b.jpg"));
        assert!(!valid_tmdb_path("a.jpg"));
        assert!(valid_tmdb_path("/abcDEF123.jpg"));
        assert!(!ALLOWED_SIZES.contains(&"w9999"));
        assert!(valid_key("0123456789abcdef0123456789abcdef"));
        assert!(!valid_key("0123456789ABCDEF0123456789abcdef"));
        assert!(!valid_key("short"));
    }

    #[test]
    fn accepts_only_allowlisted_public_image_urls() {
        assert!(valid_image_source(
            "https://images.metahub.space/poster/medium/tt0133093/img"
        ));
        assert!(valid_image_source(
            "https://static.tvmaze.com/uploads/images/original_untouched/501/1253519.jpg"
        ));
        assert!(!valid_image_source("https://evil.example.com/poster.jpg"));
        assert!(!valid_image_source(
            "http://images.metahub.space/poster/medium/tt0133093/img"
        ));
        assert!(!valid_image_source(
            "https://images.metahub.space/poster/medium/tt0133093/img?x=1 2"
        ));
        assert!(!valid_image_source("/a//b.jpg"));
        assert_eq!(
            choose_extension(
                "https://images.metahub.space/poster/medium/tt0133093/img",
                "image/webp"
            ),
            "webp"
        );
        assert_eq!(
            choose_extension(
                "https://images.metahub.space/background/medium/tt0133093/img",
                "image/jpeg"
            ),
            "jpg"
        );
        assert_eq!(choose_extension("/abc.png", "image/jpeg"), "jpg");
    }

    #[tokio::test]
    async fn resolve_rejects_bad_keys_and_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let cache = adapter(dir.path());
        assert!(cache.resolve("../secret").await.is_err());
        let key = image_cache_key("/abc.jpg", "w500");
        assert!(cache.resolve(&key).await.unwrap().is_none());
    }

    #[test]
    fn sniffs_content_types() {
        assert_eq!(sniff_content_type(&[0xFF, 0xD8, 0xFF, 0x00]), "image/jpeg");
        assert_eq!(sniff_content_type(&[0x89, 0x50, 0x4E, 0x47]), "image/png");
        assert_eq!(
            sniff_content_type(b"not an image"),
            "application/octet-stream"
        );
    }
}
