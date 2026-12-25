//! Shared by desktop IPC and authenticated web sessions. Never accept a client path.
use axum::{http::StatusCode, Json};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

type Values = BTreeMap<String, Value>;
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    #[serde(default)]
    revision: Option<u64>,
    #[serde(default)]
    edits: BTreeMap<String, Edit>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    before: Option<Value>,
    after: Value,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Snapshot {
    revision: u64,
    values: Values,
    // Prevent first imports from old profiles from resurrecting deleted entries.
    #[serde(default)]
    removed: BTreeMap<String, BTreeSet<String>>,
}

fn validate(key: &str, value: &Value) -> bool {
    let number = |v: &Value| v.as_u64().is_some_and(|n| n <= 99);
    match key {
        "maapetit-crop-meta-v1" => value.as_object().is_some_and(|m| {
            m.len() == 2
                && matches!(value["plantingLevel"].as_u64(), Some(1..=12))
                && matches!(value["pityCount"].as_u64(), Some(0..=4))
        }),
        "maapetit-flower-inventory-v1" | "maapetit-flower-ledger-v1" => {
            value.as_object().is_some_and(|m| {
                m.len() <= 2048
                    && m.iter().all(|(id, v)| {
                        id.len() <= 128
                            && id.contains(':')
                            && if key.contains("inventory") {
                                number(v)
                            } else {
                                v.as_object().is_some_and(|row| row.len() == 5)
                                    && v["zero"].is_boolean()
                                    && ["planted", "picked", "reserve", "reminder"]
                                        .iter()
                                        .all(|k| number(&v[*k]))
                            }
                    })
            })
        }
        "maapetit-crop-owned-v1"
        | "maapetit-creature-owned-v1"
        | "maapetit-flower-owned-v1"
        | "maapetit-neighbor-met-v1"
        | "maapetit-furniture-owned-v1"
        | "maapetit-clothing-owned-v1"
        | "maapetit-starsea-visited-v1"
        | "maapetit-starsea-chest-v1" => value.as_array().is_some_and(|ids| {
            ids.len() <= 30000
                && ids.iter().all(|id| {
                    id.as_u64().is_some()
                        || id.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 160)
                })
        }),
        _ => false,
    }
}

fn merge(state: &mut Snapshot, key: String, edit: Edit) -> Result<(), String> {
    if !validate(&key, &edit.after) || edit.before.as_ref().is_some_and(|v| !validate(&key, v)) {
        return Err("invalid progress".into());
    }
    let previous = edit.before.as_ref().unwrap_or(&Value::Null);
    let removed = state.removed.entry(key.clone()).or_default();
    let current = state.values.entry(key.clone()).or_insert_with(|| {
        if edit.after.is_array() {
            serde_json::json!([])
        } else {
            serde_json::json!({})
        }
    });
    // Apply only the differences the sender actually made, not its entire stale snapshot.
    if let Some(ids) = edit.after.as_array() {
        let convert = |v: &Value| {
            v.as_array()
                .into_iter()
                .flatten()
                .map(|id| (id.to_string(), id.clone()))
                .collect::<Values>()
        };
        let old = convert(previous);
        let mut result = convert(current);
        let next = convert(&edit.after);
        for id in old.keys().filter(|id| !next.contains_key(*id)) {
            result.remove(id);
            removed.insert(id.clone());
        }
        for id in ids {
            let k = id.to_string();
            if old.contains_key(&k) || (edit.before.is_none() && removed.contains(&k)) {
                continue;
            }
            removed.remove(&k);
            result.insert(k, id.clone());
        }
        *current = Value::Array(result.into_values().collect());
    } else {
        let map = current.as_object_mut().ok_or("bad state")?;
        let next = edit.after.as_object().ok_or("bad edit")?;
        if let Some(old) = previous.as_object() {
            for k in old.keys().filter(|k| !next.contains_key(*k)) {
                map.remove(k);
                removed.insert(k.clone());
            }
        }
        for (k, v) in next {
            if edit.before.is_none() && (map.contains_key(k) || removed.contains(k)) {
                continue;
            }
            if previous.get(k) != Some(v) {
                removed.remove(k);
                map.insert(k.clone(), v.clone());
            }
        }
    }
    if !validate(&key, current) {
        return Err("progress limit".into());
    }
    Ok(())
}

fn transact(dir: &Path, change: Change) -> Result<Option<Snapshot>, String> {
    fs::create_dir_all(dir).map_err(|_| "directory")?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("progress.lock"))
        .map_err(|_| "open lock")?;
    lock.lock().map_err(|_| "lock")?;
    let file = dir.join("progress.json");
    let mut state: Snapshot = match fs::read(&file) {
        Ok(raw) => serde_json::from_slice(&raw).map_err(|_| "unreadable progress")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Snapshot::default(),
        Err(_) => return Err("read".into()),
    };
    if !change.edits.is_empty() {
        let original = state.values.clone();
        for (key, edit) in change.edits {
            merge(&mut state, key, edit)?
        }
        if original != state.values {
            state.revision = state.revision.checked_add(1).ok_or("revision")?;
            let bytes = serde_json::to_vec(&state).map_err(|_| "encode")?;
            if bytes.len() > 1_500_000 {
                return Err("progress limit".into());
            }
            maapetit_storage::write_atomic(&file, &bytes).map_err(|_| "write")?;
        }
    } else if change.revision == Some(state.revision) {
        return Ok(None);
    }
    state.removed.clear();
    Ok(Some(state))
}

pub async fn sync(change: Change) -> Result<Option<Snapshot>, String> {
    tokio::task::spawn_blocking(move || {
        let dir = maapetit_storage::get_app_data_dir()?.join("config/handbook");
        transact(&dir, change)
    })
    .await
    .map_err(|_| "worker".to_string())?
}

pub(super) async fn endpoint(
    Json(change): Json<Change>,
) -> Result<Json<Option<Snapshot>>, StatusCode> {
    sync(change)
        .await
        .map(Json)
        .map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const KEY: &str = "maapetit-crop-owned-v1";
    fn edit(before: Value, after: Value) -> Change {
        serde_json::from_value(json!({"edits":{(KEY):{"before":before,"after":after}}})).unwrap()
    }

    #[test]
    fn merges_profiles_concurrent_changes_and_respects_deletions() {
        let tmp = tempfile::tempdir().unwrap();
        let save = |change| transact(tmp.path(), change).unwrap().unwrap().values[KEY].clone();
        assert_eq!(save(edit(Value::Null, json!([1]))), json!([1]));
        assert_eq!(save(edit(Value::Null, json!([2]))), json!([1, 2]));
        assert_eq!(
            save(edit(json!([1, 2]), json!([1, 2, 3]))),
            json!([1, 2, 3])
        );
        assert_eq!(save(edit(json!([1, 2]), json!([2]))), json!([2, 3]));
        assert_eq!(save(edit(Value::Null, json!([1, 4]))), json!([2, 3, 4]));
        assert_eq!(
            save(edit(json!([2, 3, 4]), json!([1, 2, 3, 4]))),
            json!([1, 2, 3, 4])
        );
        assert_eq!(save(Change::default()), json!([1, 2, 3, 4]));
    }

    #[test]
    fn invalid_batches_and_unreadable_files_are_not_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        transact(dir, edit(Value::Null, json!([1]))).unwrap();
        let mut invalid = edit(json!([1]), json!([]));
        invalid.edits.insert(
            "unknown".into(),
            Edit {
                before: None,
                after: json!([]),
            },
        );
        assert!(transact(dir, invalid).is_err());
        assert_eq!(
            transact(dir, Change::default()).unwrap().unwrap().values[KEY],
            json!([1])
        );
        let file = dir.join("progress.json");
        fs::write(&file, b"broken").unwrap();
        assert!(transact(dir, edit(Value::Null, json!([1]))).is_err());
        assert_eq!(fs::read(file).unwrap(), b"broken");
    }
}
