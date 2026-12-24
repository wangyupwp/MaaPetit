use maapetit_credentials as store;

pub trait CredentialStore {
    // Called only after the existing encrypted fields validated with this key.
    fn confirm_project_key(&self, _account: &str, _key: &str) -> Result<(), String> {
        Ok(())
    }
    fn list_accounts(&self) -> Result<Vec<String>, String>;
    fn set(&self, account: &str, secret: &str) -> Result<(), String>;
    fn get(&self, account: &str) -> Result<Option<String>, String>;
    fn delete(&self, account: &str) -> Result<(), String>;
}

/// 操作系统凭据库。
pub struct OsCredentialStore;

impl CredentialStore for OsCredentialStore {
    #[cfg(windows)]
    fn confirm_project_key(&self, account: &str, key: &str) -> Result<(), String> {
        store::device::set(account, key)
    }
    fn list_accounts(&self) -> Result<Vec<String>, String> {
        store::list_accounts()
    }
    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        #[cfg(windows)]
        if account.starts_with("config-v2:") {
            return store::device::set(account, secret);
        }
        store::set(account, secret)
    }

    fn get(&self, account: &str) -> Result<Option<String>, String> {
        #[cfg(windows)]
        if account.starts_with("config-v2:") {
            if let Some(key) = store::device::get(account)? {
                return Ok(Some(key));
            }
            // Read the legacy user's key without promoting an unverified candidate.
        }
        store::get(account)
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        #[cfg(windows)]
        if account.starts_with("config-v2:") {
            store::delete(account)?;
            return store::device::delete(account);
        }
        store::delete(account)
    }
}

pub(super) fn normalize_project(project: &str) -> String {
    let trimmed = project.trim();
    if trimmed.is_empty() {
        "default".to_string()
    } else {
        trimmed.to_string()
    }
}
