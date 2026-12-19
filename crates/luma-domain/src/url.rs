//! URL 白名单校验：只允许 https、默认端口、allowlist 主机；拒绝内网与 metadata 地址。

use crate::error::{DomainError, DomainResult};
use url::Url;

pub const TMDB_API_HOST: &str = "api.themoviedb.org";
/// 免费公开元数据源（无需 API Key）：TVmaze（剧集）与 Cinemeta（电影/剧集）。
pub const TVMAZE_API_HOST: &str = "api.tvmaze.com";
pub const TVMAZE_IMAGE_HOST: &str = "static.tvmaze.com";
pub const CINEMETA_API_HOST: &str = "v3-cinemeta.strem.io";
pub const CINEMETA_IMAGE_HOST: &str = "images.metahub.space";

fn is_private_host(host: &str) -> bool {
    let h = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_lowercase();
    if h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") {
        return true;
    }
    if h == "::1" || h == "0.0.0.0" {
        return true;
    }
    let octets: Vec<&str> = h.split('.').collect();
    if octets.len() == 4 && octets.iter().all(|o| o.parse::<u8>().is_ok()) {
        let a: u8 = octets[0].parse().unwrap_or(0);
        let b: u8 = octets[1].parse().unwrap_or(0);
        if a == 10 || a == 127 || (a == 192 && b == 168) || (a == 172 && (16..=31).contains(&b)) {
            return true;
        }
        // 链路本地 / 云 metadata
        if a == 169 && b == 254 {
            return true;
        }
    }
    false
}

/// 校验外部链接。`allowlist` 为精确主机名列表（大小写不敏感）。
pub fn validate_https_url(raw: &str, allowlist: &[&str]) -> DomainResult<Url> {
    let parsed = Url::parse(raw).map_err(|_| DomainError::UrlRejected("unparsable".into()))?;
    if parsed.scheme() != "https" {
        return Err(DomainError::UrlRejected("scheme".into()));
    }
    if parsed.username() != "" || parsed.password().is_some() {
        return Err(DomainError::UrlRejected("userinfo".into()));
    }
    match parsed.port() {
        None | Some(443) => {}
        Some(_) => return Err(DomainError::UrlRejected("port".into())),
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| DomainError::UrlRejected("host".into()))?
        .to_lowercase();
    if is_private_host(&host) {
        return Err(DomainError::UrlRejected("private_host".into()));
    }
    if !allowlist.iter().any(|a| a.eq_ignore_ascii_case(&host)) {
        return Err(DomainError::UrlRejected("not_allowlisted".into()));
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_allowlisted_https() {
        assert!(validate_https_url(
            "https://api.themoviedb.org/3/configuration",
            &[TMDB_API_HOST]
        )
        .is_ok());
    }

    #[test]
    fn rejects_http_and_other_hosts() {
        assert!(validate_https_url("http://api.themoviedb.org/3", &[TMDB_API_HOST]).is_err());
        assert!(validate_https_url("https://evil.example.com/3", &[TMDB_API_HOST]).is_err());
    }

    #[test]
    fn rejects_non_default_port_and_userinfo() {
        assert!(validate_https_url("https://api.themoviedb.org:8443/3", &[TMDB_API_HOST]).is_err());
        assert!(validate_https_url("https://u:p@api.themoviedb.org/3", &[TMDB_API_HOST]).is_err());
    }

    #[test]
    fn rejects_private_and_metadata_hosts() {
        assert!(validate_https_url("https://127.0.0.1/x", &["127.0.0.1"]).is_err());
        assert!(
            validate_https_url("https://169.254.169.254/latest", &["169.254.169.254"]).is_err()
        );
        assert!(validate_https_url("https://localhost/x", &["localhost"]).is_err());
    }

    #[test]
    fn rejects_file_and_ftp() {
        assert!(validate_https_url("file:///C:/Windows/system32", &[TMDB_API_HOST]).is_err());
        assert!(validate_https_url("ftp://api.themoviedb.org/x", &[TMDB_API_HOST]).is_err());
    }
}
