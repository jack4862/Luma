//! ffprobe / ffmpeg 适配器：技术元数据探测与字幕提取。
//!
//! - 媒体路径由 Rust 从数据库读取后传入，不接受前端字符串；
//! - 只读参数，不写任何用户文件；
//! - 子进程带超时，失败按稳定错误码映射。

use luma_application::ports::{ProberPort, SubtitlePort};
use luma_application::records::{SubtitleTrackRef, TechnicalInfo};
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::subtitle::decode_subtitle;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

#[derive(Debug, Clone)]
pub struct BinaryPaths {
    pub mpv: PathBuf,
    pub ffprobe: PathBuf,
    pub ffmpeg: PathBuf,
}

impl BinaryPaths {
    pub fn resolve() -> Self {
        Self {
            mpv: resolve_binary("mpv"),
            ffprobe: resolve_binary("ffprobe"),
            ffmpeg: resolve_binary("ffmpeg"),
        }
    }
}

pub fn resolve_binary(name: &str) -> PathBuf {
    let exe_name = format!("{name}.exe");
    if let Ok(dir) = std::env::var("LUMA_BIN_DIR") {
        let candidate = PathBuf::from(dir).join(&exe_name);
        if candidate.exists() {
            return candidate;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for candidate in [dir.join("binaries").join(&exe_name), dir.join(&exe_name)] {
                if candidate.exists() {
                    return candidate;
                }
            }
        }
    }
    PathBuf::from(&exe_name)
}

#[derive(Debug, Deserialize)]
struct ProbeOutput {
    format: Option<ProbeFormat>,
    streams: Option<Vec<ProbeStream>>,
}

#[derive(Debug, Deserialize)]
struct ProbeFormat {
    duration: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ProbeStream {
    index: Option<i64>,
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<i32>,
    height: Option<i32>,
    tags: Option<serde_json::Map<String, serde_json::Value>>,
}

#[derive(Clone)]
pub struct FfprobeAdapter {
    pub ffprobe: PathBuf,
    pub ffmpeg: PathBuf,
}

impl FfprobeAdapter {
    pub fn new(paths: &BinaryPaths) -> Self {
        Self {
            ffprobe: paths.ffprobe.clone(),
            ffmpeg: paths.ffmpeg.clone(),
        }
    }

    async fn run_probe(&self, path: &str) -> DomainResult<ProbeOutput> {
        let mut cmd = Command::new(&self.ffprobe);
        cmd.args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            path,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
        crate::win::hide_console(&mut cmd);

        let output = tokio::time::timeout(Duration::from_secs(30), cmd.output())
            .await
            .map_err(|_| DomainError::Timeout("ffprobe".into()))?
            .map_err(|e| DomainError::Unavailable(e.to_string()))?;

        if !output.status.success() {
            return Err(DomainError::MediaUnsupported("ffprobe failed".into()));
        }
        serde_json::from_slice(&output.stdout)
            .map_err(|_| DomainError::MediaUnsupported("ffprobe json".into()))
    }

    async fn run_extract(&self, path: &str, stream_index: i64) -> DomainResult<Vec<u8>> {
        let mut cmd = Command::new(&self.ffmpeg);
        cmd.args([
            "-v",
            "error",
            "-nostdin",
            "-i",
            path,
            "-map",
            &format!("0:{stream_index}"),
            "-f",
            "srt",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
        crate::win::hide_console(&mut cmd);

        let output = tokio::time::timeout(Duration::from_secs(120), cmd.output())
            .await
            .map_err(|_| DomainError::Timeout("ffmpeg".into()))?
            .map_err(|e| DomainError::Unavailable(e.to_string()))?;
        if !output.status.success() {
            return Err(DomainError::MediaUnsupported("subtitle extract".into()));
        }
        Ok(output.stdout)
    }
}

/// 抓取指定时间点的预览帧（JPEG，宽 320，保持宽高比），供进度条悬停预览使用。
/// 只读本地视频文件，不写任何用户文件；失败或超时由调用方降级为仅显示时间。
pub async fn capture_preview_frame(
    ffmpeg: &Path,
    input: &str,
    time_ms: i64,
) -> DomainResult<Vec<u8>> {
    let seek = format!("{:.3}", time_ms.max(0) as f64 / 1000.0);
    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-v",
        "error",
        "-nostdin",
        "-ss",
        &seek,
        "-i",
        input,
        "-frames:v",
        "1",
        "-an",
        "-sn",
        "-vf",
        "scale=320:-2:flags=lanczos",
        "-q:v",
        "5",
        "-f",
        "image2pipe",
        "-vcodec",
        "mjpeg",
        "pipe:1",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    crate::win::hide_console(&mut cmd);

    let output = tokio::time::timeout(Duration::from_secs(4), cmd.output())
        .await
        .map_err(|_| DomainError::Timeout("ffmpeg preview".into()))?
        .map_err(|e| DomainError::Unavailable(e.to_string()))?;
    if !output.status.success() || output.stdout.is_empty() {
        return Err(DomainError::MediaUnsupported("preview frame failed".into()));
    }
    Ok(output.stdout)
}

fn language_of(tags: &Option<serde_json::Map<String, serde_json::Value>>) -> Option<String> {
    tags.as_ref()
        .and_then(|t| t.get("language"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

fn title_of(tags: &Option<serde_json::Map<String, serde_json::Value>>) -> Option<String> {
    tags.as_ref()
        .and_then(|t| t.get("title"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

fn resolution_of(width: Option<i32>, height: Option<i32>) -> Option<String> {
    match (width, height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Some(match h {
            h if h >= 2000 => "4K".to_string(),
            h if h >= 1000 => "1080p".to_string(),
            h if h >= 700 => "720p".to_string(),
            _ => format!("{h}p"),
        }),
        _ => None,
    }
}

#[async_trait::async_trait]
impl ProberPort for FfprobeAdapter {
    async fn probe(&self, path: &str) -> DomainResult<TechnicalInfo> {
        let output = self.run_probe(path).await?;
        let mut info = TechnicalInfo {
            duration_ms: output
                .format
                .as_ref()
                .and_then(|f| f.duration.as_ref())
                .and_then(|d| d.parse::<f64>().ok())
                .map(|s| (s * 1000.0) as i64),
            ..TechnicalInfo::default()
        };

        if let Some(streams) = output.streams {
            for s in streams {
                match s.codec_type.as_deref() {
                    Some("video") => {
                        if info.video_codec.is_none() {
                            info.video_codec = s.codec_name.clone();
                            info.width = s.width;
                            info.height = s.height;
                            info.resolution = resolution_of(s.width, s.height);
                        }
                    }
                    Some("audio") => {
                        info.audio_tracks += 1;
                        if info.audio_codec.is_none() {
                            info.audio_codec = s.codec_name.clone();
                        }
                    }
                    Some("subtitle") => {
                        info.subtitle_tracks += 1;
                        if let Some(index) = s.index {
                            info.subtitle_stream_indices.push(index);
                        }
                        if let Some(lang) = language_of(&s.tags) {
                            info.subtitle_languages.push(lang);
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(info)
    }
}

const TEXT_SUBTITLE_CODECS: &[&str] = &[
    "subrip",
    "ass",
    "ssa",
    "mov_text",
    "webvtt",
    "text",
    "srt",
    "subviewer",
    "microdvd",
];

fn sidecar_candidates(media_path: &str, allowed_root: &str) -> Vec<PathBuf> {
    let media = Path::new(media_path);
    let Some(stem) = media.file_stem() else {
        return Vec::new();
    };
    let Some(dir) = media.parent() else {
        return Vec::new();
    };
    let root = crate::fs::canonicalize(allowed_root).unwrap_or_else(|_| allowed_root.to_string());
    // 按路径分量比较并统一大小写，避免 `D:\media` 命中 `D:\media-evil` 这类前缀逃逸。
    let root_path = PathBuf::from(root.to_lowercase());
    let mut out = Vec::new();
    for ext in ["srt", "ass", "ssa", "vtt"] {
        let candidate = dir.join(format!("{}.{ext}", stem.to_string_lossy()));
        let Ok(resolved) = std::fs::canonicalize(&candidate) else {
            continue;
        };
        let resolved_lower = PathBuf::from(crate::fs::strip_verbatim(&resolved).to_lowercase());
        if resolved_lower.starts_with(&root_path) {
            out.push(resolved);
        }
    }
    out
}

#[async_trait::async_trait]
impl SubtitlePort for FfprobeAdapter {
    async fn list_embedded(&self, path: &str) -> DomainResult<Vec<SubtitleTrackRef>> {
        let output = self.run_probe(path).await?;
        let mut tracks = Vec::new();
        if let Some(streams) = output.streams {
            for s in streams {
                if s.codec_type.as_deref() != Some("subtitle") {
                    continue;
                }
                let codec = s.codec_name.clone().unwrap_or_default();
                if !TEXT_SUBTITLE_CODECS
                    .iter()
                    .any(|c| *c == codec.to_lowercase())
                {
                    continue;
                }
                if let Some(index) = s.index {
                    tracks.push(SubtitleTrackRef {
                        stream_index: index,
                        language: language_of(&s.tags),
                        title: title_of(&s.tags),
                        codec: Some(codec),
                    });
                }
            }
        }
        Ok(tracks)
    }

    async fn extract(&self, path: &str, stream_index: i64) -> DomainResult<String> {
        let bytes = self.run_extract(path, stream_index).await?;
        decode_subtitle(&bytes)
    }

    async fn sidecar_text(&self, path: &str, allowed_root: &str) -> DomainResult<Option<String>> {
        for candidate in sidecar_candidates(path, allowed_root) {
            let bytes =
                std::fs::read(&candidate).map_err(|e| DomainError::Storage(e.to_string()))?;
            if bytes.is_empty() {
                continue;
            }
            return decode_subtitle(&bytes).map(Some);
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecar_only_inside_allowed_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("media");
        let evil = dir.path().join("media-evil");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&evil).unwrap();

        let media = root.join("movie.mkv");
        std::fs::write(&media, b"x").unwrap();
        std::fs::write(root.join("movie.srt"), b"1\n").unwrap();
        std::fs::write(evil.join("movie.srt"), b"2\n").unwrap();

        let found = sidecar_candidates(&media.to_string_lossy(), &root.to_string_lossy());
        assert_eq!(found.len(), 1);
        assert!(found[0]
            .to_string_lossy()
            .to_lowercase()
            .contains("media\\movie.srt"));

        // 把媒体路径换成逃逸目录：根目录外的字幕一律不被接受。
        let outside = evil.join("movie.mkv");
        std::fs::write(&outside, b"x").unwrap();
        let escaped = sidecar_candidates(&outside.to_string_lossy(), &root.to_string_lossy());
        assert!(
            escaped.is_empty(),
            "根目录外的同名字幕必须被拒绝：{escaped:?}"
        );
    }

    #[test]
    fn sidecar_skips_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("movie.mkv");
        std::fs::write(&media, b"x").unwrap();
        assert!(
            sidecar_candidates(&media.to_string_lossy(), &dir.path().to_string_lossy()).is_empty()
        );
    }
}
