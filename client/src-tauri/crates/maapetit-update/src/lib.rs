//! Release discovery, download integrity and installation.
mod download;
mod installer;
mod living_icons;
mod mirrorchyan;
mod project_patch;
mod types;
mod update;
mod update_mirrors;

pub use download::{
    cancel_download, download_file, get_github_release_by_version, get_github_releases,
    GitHubFetchError,
};
pub use living_icons::{
    install_living_icon_pack, living_icon_pack, living_icon_pack_bytes, LivingIconPack,
};
pub use mirrorchyan::check_mirrorchyan_update;
pub use project_patch::apply_project_patch;
pub use types::{ChangesJson, DownloadProgressEvent, DownloadResult, GitHubAsset, GitHubRelease};
pub use update::{
    apply_full_update, apply_incremental_update, check_changes_json, cleanup_dir_contents,
    cleanup_extract_dir, cleanup_update_artifacts, extract_zip, fallback_update, move_file_to_old,
};

/// Host-controlled portable update workflow.
pub mod portable;

/// Match the download router even if a browser configured a proxy scheme the desktop cannot parse.
pub fn is_official_asset(url: &str) -> bool {
    update_mirrors::release_asset(url).is_some()
}

#[cfg(test)]
mod tests {
    use super::{is_official_asset, update_mirrors};

    #[test]
    fn official_asset_check_separates_github_releases_from_direct_downloads() {
        let github = format!(
            "https://github.com/{}/releases/download/v1.0.0/MaaPetit-v1.0.0-win-x86_64.zip",
            update_mirrors::CONFIG.repository
        );
        assert!(is_official_asset(&github));
        assert!(!is_official_asset(
            "https://cdn.mirrorchyan.com/pkg/MaaPetit.patch.zip"
        ));
        assert!(!is_official_asset("https://aka.ms/vc14/vc_redist.x64.exe"));
    }
}

pub mod fork_version;

/// Detached signature for disk images, which have no directly readable manifest.
pub async fn fetch_signature(url: &str, proxy: Option<&str>) -> Result<Vec<u8>, String> {
    let mut client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(20));
    if let Some(proxy) = proxy {
        client = client.proxy(reqwest::Proxy::all(proxy).map_err(|e| e.to_string())?);
    }
    let mut response = client.build().map_err(|e| e.to_string())?
        .get(url).send().await.and_then(reqwest::Response::error_for_status)
        .map_err(|e| e.to_string())?;
    let mut signature = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if signature.len() + chunk.len() > 64 {
            return Err("Invalid signature length".into());
        }
        signature.extend_from_slice(&chunk);
    }
    Ok(signature)
}

pub fn verify_digest(name: &str, digest: &str, signature: &[u8]) -> Result<(), String> {
    ring::signature::UnparsedPublicKey::new(
        &ring::signature::ED25519,
        maapetit_config::release_key::OFFICIAL_PUBLIC_KEY,
    )
    .verify(format!("maapetit-dmg-v1\n{name}\n{digest}").as_bytes(), signature)
    .map_err(|_| "Invalid disk image signature".to_string())
}
