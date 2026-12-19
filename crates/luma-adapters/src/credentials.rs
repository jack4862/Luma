//! 凭据存储：Windows 凭据管理器（Generic 凭据），非 Windows 环境退化为内存实现。
//!
//! 密钥只写入系统凭据管理器，数据库与日志中永远不出现明文。

use async_trait::async_trait;
use luma_application::ports::CredentialStore;
use luma_domain::error::{DomainError, DomainResult};
use std::collections::HashMap;
use std::sync::Mutex;

/// 测试与降级用内存实现（进程退出即丢失）。
#[derive(Default)]
pub struct MemoryCredentialStore {
    inner: Mutex<HashMap<String, String>>,
}

impl MemoryCredentialStore {
    fn key(service: &str, account: &str) -> String {
        format!("{service}/{account}")
    }
}

#[async_trait]
impl CredentialStore for MemoryCredentialStore {
    async fn get(&self, service: &str, account: &str) -> DomainResult<Option<String>> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.get(&Self::key(service, account)).cloned())
    }

    async fn set(&self, service: &str, account: &str, secret: &str) -> DomainResult<()> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(Self::key(service, account), secret.to_string());
        Ok(())
    }

    async fn delete(&self, service: &str, account: &str) -> DomainResult<()> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(&Self::key(service, account));
        Ok(())
    }
}

#[cfg(windows)]
pub struct WindowsCredentialStore;

#[cfg(windows)]
#[async_trait]
impl CredentialStore for WindowsCredentialStore {
    async fn get(&self, service: &str, account: &str) -> DomainResult<Option<String>> {
        let target = target_name(service, account);
        tokio::task::spawn_blocking(move || imp::read(&target))
            .await
            .map_err(|e| DomainError::Internal(e.to_string()))?
    }

    async fn set(&self, service: &str, account: &str, secret: &str) -> DomainResult<()> {
        let target = target_name(service, account);
        let account = account.to_string();
        let secret = secret.to_string();
        tokio::task::spawn_blocking(move || imp::write(&target, &account, &secret))
            .await
            .map_err(|e| DomainError::Internal(e.to_string()))?
    }

    async fn delete(&self, service: &str, account: &str) -> DomainResult<()> {
        let target = target_name(service, account);
        tokio::task::spawn_blocking(move || imp::delete(&target))
            .await
            .map_err(|e| DomainError::Internal(e.to_string()))?
    }
}

#[cfg(windows)]
fn target_name(service: &str, account: &str) -> String {
    format!("{service}/{account}")
}

#[cfg(windows)]
mod imp {
    use luma_domain::error::{DomainError, DomainResult};
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
    use windows_sys::Win32::Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
        CRED_TYPE_GENERIC,
    };

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn last_error() -> DomainError {
        let code = unsafe { GetLastError() };
        DomainError::Storage(format!("credential manager error {code}"))
    }

    pub fn read(target: &str) -> DomainResult<Option<String>> {
        let name = wide(target);
        let mut raw: *mut CREDENTIALW = std::ptr::null_mut();
        let ok = unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw) };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            if code == ERROR_NOT_FOUND {
                return Ok(None);
            }
            return Err(last_error());
        }
        if raw.is_null() {
            return Ok(None);
        }
        let secret = unsafe {
            let cred = &*raw;
            let size = cred.CredentialBlobSize as usize;
            let bytes = if size == 0 || cred.CredentialBlob.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(cred.CredentialBlob, size).to_vec()
            };
            CredFree(raw as *const core::ffi::c_void);
            bytes
        };
        String::from_utf8(secret)
            .map(Some)
            .map_err(|_| DomainError::Storage("credential is not utf-8".into()))
    }

    pub fn write(target: &str, account: &str, secret: &str) -> DomainResult<()> {
        let mut name = wide(target);
        let mut user = wide(account);
        let mut blob = secret.as_bytes().to_vec();
        let cred = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: name.as_mut_ptr(),
            Comment: std::ptr::null_mut(),
            LastWritten: unsafe { std::mem::zeroed() },
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: std::ptr::null_mut(),
            UserName: user.as_mut_ptr(),
        };
        let ok = unsafe { CredWriteW(&cred, 0) };
        if ok == 0 {
            return Err(last_error());
        }
        Ok(())
    }

    pub fn delete(target: &str) -> DomainResult<()> {
        let name = wide(target);
        let ok = unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            if code == ERROR_NOT_FOUND {
                return Ok(());
            }
            return Err(last_error());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn memory_store_roundtrip() {
        let store = MemoryCredentialStore::default();
        assert!(store.get("svc", "acc").await.unwrap().is_none());
        store.set("svc", "acc", "secret").await.unwrap();
        assert_eq!(
            store.get("svc", "acc").await.unwrap().as_deref(),
            Some("secret")
        );
        store.delete("svc", "acc").await.unwrap();
        assert!(store.get("svc", "acc").await.unwrap().is_none());
    }
}
