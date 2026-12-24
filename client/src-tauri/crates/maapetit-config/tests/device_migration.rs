#![cfg(windows)]
use maapetit_config::AppConfigState;
use maapetit_credentials::{self as vault, device};
use serde_json::json;

// This integration test runs in its own process, with a unique project and temporary data root.
#[test]
fn qq_profile_survives_removal_of_legacy_user_key() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    maapetit_storage::set_runtime_dirs(None, Some(root.to_owned()));
    let project = format!(
        "MigrationFixture{}",
        root.file_name().unwrap().to_string_lossy()
    );
    let account = format!("config-v2:{project}");
    assert!(vault::get(&account).unwrap().is_none());
    std::fs::write(
        root.join("interface.json"),
        json!({"name":project}).to_string(),
    )
    .unwrap();
    let open = || AppConfigState::acquire(root, root).unwrap();
    let state = open();
    let mut config = (*state.snapshot().value).clone();
    config["settings"]["externalNotification"] = json!({
        "configs":[{"type":"qqBot","id":"qq","appSecret":"synthetic-test-value"}]
    });
    state
        .save_desktop(state.snapshot().revision, config, false)
        .unwrap();
    let encrypted = state.snapshot().value.clone();
    assert!(!encrypted.to_string().contains("synthetic-test-value"));
    drop(state);
    let key = device::get(&account).unwrap().unwrap();
    device::delete(&account).unwrap();
    // No legacy credential: keep locked data intact and do not create a replacement key.
    let locked = open();
    assert_eq!(locked.snapshot().value, encrypted);
    assert!(device::get(&account).unwrap().is_none());
    drop(locked);
    vault::set(&account, &key).unwrap();
    let migrated = open();
    vault::delete(&account).unwrap();
    assert_eq!(device::get(&account).unwrap().as_ref(), Some(&key));
    assert_eq!(migrated.snapshot().value, encrypted);
    drop(migrated);
    let restored = open().desktop_config().unwrap();
    assert_eq!(
        restored["config"]["settings"]["externalNotification"]["configs"][0]["appSecret"],
        "synthetic-test-value"
    );
}
