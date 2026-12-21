//! [`ImportData`] as normalised JSON, for goldens and dry runs: users and
//! agents sorted by id, and each space's changes grouped into entities
//! (`id → {kind, field → value}`) in id and field order, with the import
//! stamp stated once. It is lossless: a change whose stamp differs from the
//! import stamp keeps its own under `"stamps"`, and a register written twice
//! keeps every value under `"rewrites"` (neither happens in a correct import).

use std::collections::BTreeMap;

use iwilldo_store::ImportData;
use iwilldo_sync::Hlc;
use serde_json::{Map, Value, json};

/// The normalised JSON of an import whose registers carry `stamp`.
pub fn import_json(data: &ImportData, stamp: Hlc) -> Value {
    let users: Vec<Value> = {
        let mut u: Vec<_> = data.users.iter().collect();
        u.sort_by_key(|u| u.id);
        u.iter()
            .map(|u| {
                json!({
                    "id": u.id, "sub": u.sub, "username": u.username, "email": u.email,
                    "name": u.name, "color": u.color,
                })
            })
            .collect()
    };
    let agents: Vec<Value> = {
        let mut a: Vec<_> = data.agents.iter().collect();
        a.sort_by_key(|(a, _)| a.id);
        a.iter()
            .map(|(a, tokens)| {
                let mut hashes: Vec<String> = tokens.iter().map(|t| hex(t)).collect();
                hashes.sort();
                json!({
                    "id": a.id, "user": a.user, "name": a.name, "created_at": a.created_at,
                    "revoked": a.revoked, "token_sha256": hashes,
                })
            })
            .collect()
    };
    let mut spaces: Vec<_> = data.spaces.iter().collect();
    spaces.sort_by_key(|(info, _)| info.id);
    let spaces: Vec<Value> = spaces
        .iter()
        .map(|(info, changes)| {
            // id → (kind, field → value)
            let mut entities: BTreeMap<String, (String, Map<String, Value>)> = BTreeMap::new();
            let mut stamps: BTreeMap<String, Value> = BTreeMap::new();
            let mut rewrites: Vec<Value> = Vec::new();
            for c in changes.iter() {
                let (kind, name, value) =
                    split_field(serde_json::to_value(&c.field).expect("fields serialise"));
                let id = c.id.to_string();
                let entry = entities
                    .entry(id.clone())
                    .or_insert_with(|| (kind.clone(), Map::new()));
                if entry.0 != kind {
                    rewrites.push(json!({ "id": id, "kind": kind, "field": name, "value": value }));
                    continue;
                }
                if let Some(old) = entry.1.insert(name.clone(), value.clone()) {
                    rewrites.push(json!({ "id": id, "field": name, "first": old, "then": value }));
                }
                if c.hlc != stamp {
                    stamps.insert(format!("{id}.{name}"), json!(c.hlc));
                }
            }
            let entities: Map<String, Value> = entities
                .into_iter()
                .map(|(id, (kind, fields))| (id, json!({ "kind": kind, "fields": fields })))
                .collect();
            let mut space = json!({
                "id": info.id, "name": info.name, "members": info.members,
                "changes": changes.len(), "entities": entities,
            });
            if !stamps.is_empty() {
                space["stamps"] = json!(stamps);
            }
            if !rewrites.is_empty() {
                space["rewrites"] = json!(rewrites);
            }
            space
        })
        .collect();
    canonical(json!({ "stamp": stamp, "users": users, "agents": agents, "spaces": spaces }))
}

/// Every object's keys in sorted order, whether or not another crate in the
/// build turns on serde_json's `preserve_order` (feature unification makes
/// the workspace build differ from a single-crate one otherwise).
pub fn canonical(v: Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(k, v)| (k, canonical(v)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.into_iter().map(canonical).collect()),
        other => other,
    }
}

/// `{"task": {"title": "x"}}` → `("task", "title", "x")`.
fn split_field(v: Value) -> (String, String, Value) {
    let Value::Object(outer) = v else {
        return (String::new(), String::new(), v);
    };
    let Some((kind, inner)) = outer.into_iter().next() else {
        return (String::new(), String::new(), Value::Null);
    };
    match inner {
        Value::Object(fields) => match fields.into_iter().next() {
            Some((name, value)) => (kind, name, value),
            None => (kind, String::new(), Value::Null),
        },
        other => (kind, String::new(), other),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_come_out_sorted_whatever_the_map_type() {
        let v = canonical(json!({ "b": 1, "a": { "d": [{ "z": 0, "y": 1 }], "c": 2 } }));
        assert_eq!(
            serde_json::to_string(&v).unwrap(),
            r#"{"a":{"c":2,"d":[{"y":1,"z":0}]},"b":1}"#
        );
    }
}
