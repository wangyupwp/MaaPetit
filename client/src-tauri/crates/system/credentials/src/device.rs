//! Windows machine-scoped storage. File access is the local trust boundary.
//! Only the project data key and FRPC profile opt in. Other credentials stay per user.
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_LOCAL_MACHINE, CRYPTPROTECT_UI_FORBIDDEN,
    CRYPT_INTEGER_BLOB,
};

fn path(account: &str) -> Result<PathBuf, String> {
    super::guard::validate_account(account)?;
    if !account.starts_with("config-v2:") && account != "frpc:profile" {
        return Err("Unsupported device credential".into());
    }
    let id = Sha256::digest(account.as_bytes());
    Ok(maapetit_storage::get_app_data_dir()?
        .join("config/.device")
        .join(format!("{id:x}.dpapi")))
}

fn transform(account: &str, input: &[u8], seal: bool) -> Result<Vec<u8>, String> {
    let data = CRYPT_INTEGER_BLOB {
        cbData: input
            .len()
            .try_into()
            .map_err(|_| "Device record too large")?,
        pbData: input.as_ptr().cast_mut(),
    };
    let salt = Sha256::digest(format!("{}:{account}", super::SERVICE));
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: salt.len() as u32,
        pbData: salt.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: both input blobs are borrowed for the call only. DPAPI allocates
    // the output with LocalAlloc and documents its length in cbData.
    unsafe {
        if seal {
            CryptProtectData(
                &data,
                PCWSTR::null(),
                Some(&entropy),
                None,
                None,
                CRYPTPROTECT_LOCAL_MACHINE | CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &data,
                None,
                Some(&entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
        .map_err(|_| "Device protection failed; original record preserved")?;
        if out.pbData.is_null() {
            return Err("Missing DPAPI output".into());
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        super::guard::zeroize_raw_bytes(out.pbData, out.cbData as usize);
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        Ok(bytes)
    }
}

fn read(file: &Path, account: &str) -> Result<Option<String>, String> {
    let data = match fs::read(file) {
        Ok(data) => data,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    String::from_utf8(transform(account, &data, false)?)
        .map(Some)
        .map_err(|_| "Invalid device record".into())
}

fn write(file: &Path, account: &str, value: &str) -> Result<(), String> {
    if let Some(old) = read(file, account)? {
        if old == value {
            return Ok(());
        }
        if account.starts_with("config-v2:") {
            return Err("Refusing to overwrite an existing project key".into());
        }
    }
    let sealed = transform(account, value.as_bytes(), true)?;
    if transform(account, &sealed, false)? != value.as_bytes() {
        return Err("DPAPI verification failed".into());
    }
    maapetit_storage::write_atomic(file, &sealed).map_err(|e| e.to_string())?;
    if read(file, account)?.as_deref() != Some(value) {
        return Err("Device record verification failed".into());
    }
    Ok(())
}

pub fn get(account: &str) -> Result<Option<String>, String> {
    read(&path(account)?, account)
}

pub fn set(account: &str, value: &str) -> Result<(), String> {
    write(&path(account)?, account, value)
}

pub fn delete(account: &str) -> Result<(), String> {
    match fs::remove_file(path(account)?) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_and_corruption_preserve_device_data() {
        let file = std::env::temp_dir().join(format!(
            "maapetit-dpapi-{}-{}.test",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let key = "config-v2:fixture";
        write(&file, key, "fixture-secret").unwrap();
        assert_eq!(read(&file, key).unwrap().as_deref(), Some("fixture-secret"));
        assert!(read(&file, "frpc:profile").is_err());
        assert!(write(&file, key, "other").is_err());
        let mut bytes = fs::read(&file).unwrap();
        assert!(!bytes.windows(14).any(|x| x == b"fixture-secret"));
        bytes[0] ^= 1;
        fs::write(&file, &bytes).unwrap();
        assert!(write(&file, key, "replacement").is_err());
        assert_eq!(fs::read(&file).unwrap(), bytes);
        fs::remove_file(file).unwrap();
    }
}
