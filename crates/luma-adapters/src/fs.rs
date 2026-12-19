//! 真实文件系统：只读遍历，不跟随重解析点，不修改任何用户文件。

use luma_application::ports::{FileSystemPort, WalkProgress};
use luma_application::records::ScannedFile;
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::parser::is_media_extension;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Default, Clone)]
pub struct RealFileSystem;

pub(crate) fn strip_verbatim(path: &Path) -> String {
    let raw = path.to_string_lossy().to_string();
    raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_string()
}

pub fn canonicalize(path: &str) -> DomainResult<String> {
    let canonical = std::fs::canonicalize(path).map_err(|_| DomainError::MediaNotFound)?;
    Ok(strip_verbatim(&canonical))
}

pub fn normalize_path(path: &str) -> String {
    path.to_lowercase()
}

#[cfg(windows)]
fn file_identity(path: &Path) -> (Option<String>, Option<String>) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let Ok(file) = std::fs::File::open(path) else {
        return (None, None);
    };
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle() as HANDLE, &mut info) };
    if ok == 0 {
        return (None, None);
    }
    let serial = info.dwVolumeSerialNumber as u64;
    let index = ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64;
    if serial == 0 || index == 0 {
        return (None, None);
    }
    (
        Some(format!("{serial:016x}")),
        Some(format!("{index:016x}")),
    )
}

#[cfg(not(windows))]
fn file_identity(_path: &Path) -> (Option<String>, Option<String>) {
    (None, None)
}

fn collect_blocking(
    root: String,
    ignore_ext: Vec<String>,
    cancel: Arc<AtomicBool>,
    progress: WalkProgress,
) -> DomainResult<Vec<ScannedFile>> {
    let root_path = PathBuf::from(&root);
    if !root_path.is_dir() {
        return Err(DomainError::MediaNotFound);
    }

    let mut out: Vec<ScannedFile> = Vec::new();
    let mut stack = vec![root_path];
    let mut seen: i64 = 0;

    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let meta = match std::fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            let file_type = meta.file_type();
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                stack.push(path);
                continue;
            }
            if !file_type.is_file() {
                continue;
            }
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if ignore_ext.iter().any(|e| e.eq_ignore_ascii_case(&ext)) {
                continue;
            }
            if !is_media_extension(&ext) {
                continue;
            }
            let metadata = match std::fs::metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            let mtime_ns = metadata
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as i64)
                .unwrap_or(0);
            let (volume_serial, file_index) = file_identity(&path);
            let canonical = match std::fs::canonicalize(&path) {
                Ok(c) => strip_verbatim(&c),
                Err(_) => continue,
            };
            out.push(ScannedFile {
                path: canonical.clone(),
                normalized_path: normalize_path(&canonical),
                size_bytes: metadata.len() as i64,
                mtime_ns,
                volume_serial,
                file_index,
            });
            seen += 1;
            if seen % 200 == 0 {
                progress(seen);
            }
        }
    }
    progress(seen);
    Ok(out)
}

#[async_trait::async_trait]
impl FileSystemPort for RealFileSystem {
    async fn collect(
        &self,
        root: &str,
        ignore_ext: &[String],
        cancel: Arc<AtomicBool>,
        progress: WalkProgress,
    ) -> DomainResult<Vec<ScannedFile>> {
        let root = root.to_string();
        let ignore = ignore_ext.to_vec();
        tokio::task::spawn_blocking(move || collect_blocking(root, ignore, cancel, progress))
            .await
            .map_err(|e| DomainError::Internal(e.to_string()))?
    }

    fn exists(&self, path: &str) -> bool {
        Path::new(path).exists()
    }

    fn canonical(&self, path: &str) -> DomainResult<String> {
        canonicalize(path)
    }
}
