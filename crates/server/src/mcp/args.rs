//! The 16 tools' input schemas (as `zod` checks, in the fork's key order)
//! and the typed arguments they parse into. `docs/mcp.md` lists the deltas
//! from the fork: `time` and `durationMinutes` are gone from every shape (so
//! zod-style stripping accepts and ignores them), and `schedule_tasks` and
//! `move_tasks` entries take the REST `placement`.

use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use super::zod::{NumCheck, Schema, StrCheck};

/// A field that may be absent, `null`, or a value (`.nullable().optional()`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Patch<T> {
    #[default]
    Absent,
    Null,
    Value(T),
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Patch<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match Option::<T>::deserialize(d)? {
            None => Patch::Null,
            Some(v) => Patch::Value(v),
        })
    }
}

impl<T> Patch<T> {
    pub fn is_absent(&self) -> bool {
        matches!(self, Patch::Absent)
    }
}

/// The REST placement (`{"kind": "first" | "last" | "before" | "after", "anchorId"}`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Placement {
    First,
    Last,
    Before {
        #[serde(rename = "anchorId")]
        anchor_id: String,
    },
    After {
        #[serde(rename = "anchorId")]
        anchor_id: String,
    },
}

// ───────────────────────────── schemas ─────────────────────────────

fn string() -> Schema {
    Schema::String(vec![])
}

fn title() -> Schema {
    Schema::String(vec![StrCheck::Trim, StrCheck::Min(1)])
}

pub fn date() -> Schema {
    Schema::String(vec![StrCheck::IsoDate])
}

fn nature() -> Schema {
    Schema::Enum(&["red", "green", "unknown"])
}

fn space_id() -> (&'static str, Schema) {
    ("spaceId", string().optional())
}

fn ids(max: usize) -> Schema {
    string().array(Some(1), Some(max))
}

fn batch(item: Schema) -> Schema {
    item.array(Some(1), Some(iwilldo_domain::MAX_BATCH))
}

/// The REST `PlacementSchema` (a discriminated union of strict objects).
pub fn placement() -> Schema {
    let anchored = |kind: &'static str| {
        Schema::StrictObject(vec![
            ("kind", Schema::Literal(kind)),
            ("anchorId", Schema::String(vec![StrCheck::Min(1)])),
        ])
    };
    Schema::Discriminated {
        key: "kind",
        options: vec![
            (
                "first",
                Schema::StrictObject(vec![("kind", Schema::Literal("first"))]),
            ),
            (
                "last",
                Schema::StrictObject(vec![("kind", Schema::Literal("last"))]),
            ),
            ("before", anchored("before")),
            ("after", anchored("after")),
        ],
    }
}

fn new_task_fields() -> Vec<(&'static str, Schema)> {
    vec![
        ("title", title()),
        ("content", string().optional()),
        ("nature", nature().optional()),
        ("date", date().optional()),
        ("stash", Schema::Boolean.optional()),
        (
            "checklist",
            Schema::String(vec![StrCheck::Min(1)])
                .array(None, Some(50))
                .optional(),
        ),
    ]
}

fn new_project_fields() -> Vec<(&'static str, Schema)> {
    vec![
        ("title", title()),
        ("icon", string().optional()),
        (
            "sections",
            Schema::Object(vec![
                ("title", title()),
                (
                    "tasks",
                    Schema::Object(new_task_fields())
                        .array(None, Some(iwilldo_domain::MAX_BATCH))
                        .optional(),
                ),
            ])
            .array(None, Some(20))
            .optional(),
        ),
    ]
}

fn nullable_parent() -> Schema {
    string().nullable().optional()
}

/// The input schema of a kept tool, `None` for an unknown name.
pub fn schema(tool: &str) -> Option<Schema> {
    let fields = match tool {
        "list_projects" => vec![space_id()],
        "get_project" => vec![
            space_id(),
            ("projectId", string()),
            ("sectionId", string().optional()),
            (
                "offset",
                Schema::Number(vec![NumCheck::Int, NumCheck::Min(0)]).optional(),
            ),
        ],
        "get_agenda" => vec![
            space_id(),
            ("from", date()),
            ("to", date()),
            ("includeOverdue", Schema::Boolean.default(json!(true))),
            ("includeStash", Schema::Boolean.default(json!(true))),
            ("includeDone", Schema::Boolean.default(json!(false))),
        ],
        "search" => vec![
            space_id(),
            ("query", title()),
            (
                "limit",
                Schema::Number(vec![NumCheck::Int, NumCheck::Min(1), NumCheck::Max(50)])
                    .default(json!(20)),
            ),
        ],
        "get_items" => vec![space_id(), ("ids", ids(50))],
        "create_tasks" => vec![
            space_id(),
            (
                "tasks",
                batch(Schema::Object({
                    let mut f = new_task_fields();
                    f.push(("sectionId", string().optional()));
                    f
                })),
            ),
        ],
        "update_tasks" => vec![
            space_id(),
            (
                "updates",
                batch(Schema::Object(vec![
                    ("id", string()),
                    ("title", title().optional()),
                    ("content", string().nullable().optional()),
                    ("state", Schema::Enum(&["todo", "done"]).optional()),
                    ("nature", nature().nullable().optional()),
                    (
                        "assignee",
                        Schema::String(vec![StrCheck::Email]).nullable().optional(),
                    ),
                ])),
            ),
        ],
        "schedule_tasks" => vec![
            space_id(),
            (
                "changes",
                batch(Schema::Object(vec![
                    ("id", string()),
                    ("date", date().nullable().optional()),
                    ("stash", Schema::Boolean.optional()),
                    ("placement", placement().optional()),
                ])),
            ),
        ],
        "move_tasks" => vec![
            space_id(),
            (
                "moves",
                batch(Schema::Object(vec![
                    ("id", string()),
                    ("sectionId", string()),
                    ("placement", placement().optional()),
                ])),
            ),
        ],
        "delete_tasks" | "delete_projects" | "delete_folders" => {
            vec![space_id(), ("ids", ids(iwilldo_domain::MAX_BATCH))]
        }
        "create_project" => {
            let mut f = vec![space_id()];
            f.extend(new_project_fields());
            f.push(("parentId", string().optional()));
            f
        }
        "create_folder" => vec![
            space_id(),
            ("title", title()),
            ("parentId", string().optional()),
            (
                "projects",
                Schema::Object(new_project_fields())
                    .array(None, Some(20))
                    .optional(),
            ),
        ],
        "update_projects" => vec![
            space_id(),
            (
                "updates",
                batch(Schema::Object(vec![
                    ("id", string()),
                    ("title", title().optional()),
                    ("icon", string().optional()),
                    ("parentId", nullable_parent()),
                ])),
            ),
        ],
        "update_folders" => vec![
            space_id(),
            (
                "updates",
                batch(Schema::Object(vec![
                    ("id", string()),
                    ("title", title().optional()),
                    ("parentId", nullable_parent()),
                ])),
            ),
        ],
        _ => return None,
    };
    Some(Schema::Object(fields))
}

// ───────────────────────────── arguments ─────────────────────────────

/// Every tool's `spaceId`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceArg {
    pub space_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetProject {
    pub project_id: String,
    pub section_id: Option<String>,
    pub offset: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetAgenda {
    pub from: String,
    pub to: String,
    pub include_overdue: bool,
    pub include_stash: bool,
    pub include_done: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Search {
    pub query: String,
    pub limit: usize,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Ids {
    pub ids: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewTask {
    pub title: String,
    pub content: Option<String>,
    pub nature: Option<String>,
    pub date: Option<String>,
    pub stash: Option<bool>,
    pub checklist: Option<Vec<String>>,
    #[serde(default)]
    pub section_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CreateTasks {
    pub tasks: Vec<NewTask>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct TaskUpdate {
    pub id: String,
    pub title: Option<String>,
    #[serde(default)]
    pub content: Patch<String>,
    pub state: Option<String>,
    #[serde(default)]
    pub nature: Patch<String>,
    #[serde(default)]
    pub assignee: Patch<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct UpdateTasks {
    pub updates: Vec<TaskUpdate>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ScheduleChange {
    pub id: String,
    #[serde(default)]
    pub date: Patch<String>,
    pub stash: Option<bool>,
    pub placement: Option<Placement>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ScheduleTasks {
    pub changes: Vec<ScheduleChange>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveEntry {
    pub id: String,
    pub section_id: String,
    pub placement: Option<Placement>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct MoveTasks {
    pub moves: Vec<MoveEntry>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct NewSection {
    pub title: String,
    pub tasks: Option<Vec<NewTask>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProject {
    pub title: String,
    pub icon: Option<String>,
    pub sections: Option<Vec<NewSection>>,
    #[serde(default)]
    pub parent_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateFolder {
    pub title: String,
    pub parent_id: Option<String>,
    pub projects: Option<Vec<NewProject>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectUpdate {
    pub id: String,
    pub title: Option<String>,
    pub icon: Option<String>,
    #[serde(default)]
    pub parent_id: Patch<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct UpdateProjects {
    pub updates: Vec<ProjectUpdate>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderUpdate {
    pub id: String,
    pub title: Option<String>,
    #[serde(default)]
    pub parent_id: Patch<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct UpdateFolders {
    pub updates: Vec<FolderUpdate>,
}

/// Deserialises validated arguments (they match the schema, so this only
/// fails on a bug).
pub fn typed<T: for<'de> Deserialize<'de>>(value: &Value) -> T {
    serde_json::from_value(value.clone()).expect("validated arguments match their type")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::zod::{parse, render_issues};

    fn check(tool: &str, args: Value) -> Result<Value, String> {
        parse(&schema(tool).unwrap(), Some(&args))
            .map(|v| v.unwrap())
            .map_err(|issues| render_issues(&issues))
    }

    /// `tools.json` is the fork's `tools/list` (captured by S4) with only
    /// the documented changes (`docs/mcp.md` §2).
    #[test]
    fn tools_are_the_forks_minus_the_documented_changes() {
        let fork: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/wbd/m0-first/tools-list.json"
        ))
        .unwrap();
        let ours: Value = serde_json::from_str(include_str!("tools.json")).unwrap();
        let kept: Vec<&Value> = fork["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| !t["name"].as_str().unwrap().ends_with("_comments"))
            .collect();
        let ours = ours.as_array().unwrap();
        assert_eq!(kept.len(), ours.len());
        let changed_descriptions = [
            "get_project",
            "search",
            "get_items",
            "update_tasks",
            "schedule_tasks",
            "move_tasks",
            "delete_projects",
        ];
        fn strip(schema: &mut Value) {
            if let Value::Object(map) = schema {
                if let Some(Value::Object(props)) = map.get_mut("properties") {
                    for key in ["time", "durationMinutes", "placement"] {
                        props.remove(key);
                    }
                }
                map.values_mut().for_each(strip);
            }
        }
        for (fork, ours) in kept.iter().zip(ours) {
            let name = fork["name"].as_str().unwrap();
            assert_eq!(fork["name"], ours["name"]);
            for key in ["title", "annotations", "execution"] {
                assert_eq!(fork[key], ours[key], "{name}.{key}");
            }
            if !changed_descriptions.contains(&name) {
                assert_eq!(fork["description"], ours["description"], "{name}");
            }
            let (mut a, mut b) = (fork["inputSchema"].clone(), ours["inputSchema"].clone());
            strip(&mut a);
            strip(&mut b);
            assert_eq!(a, b, "{name}");
        }
        let text = include_str!("tools.json");
        assert!(!text.contains("durationMinutes") && !text.contains("\"time\""));
        assert!(!text.contains("note") && !text.contains("comment"));
    }

    #[test]
    fn every_kept_tool_has_a_schema() {
        let tools: Value =
            serde_json::from_str(include_str!("tools.json")).expect("tools.json parses");
        for tool in tools.as_array().unwrap() {
            assert!(schema(tool["name"].as_str().unwrap()).is_some());
        }
        assert!(schema("add_comments").is_none());
    }

    #[test]
    fn the_forks_captured_validation_texts() {
        assert_eq!(
            check(
                "update_tasks",
                json!({"updates": [{"id": "x", "assignee": "not-an-email"}]})
            ),
            Err("Invalid email address at updates[0].assignee".into())
        );
        assert_eq!(
            check("get_agenda", json!({"from": "2026-12-01"})),
            Err("Invalid input: expected string, received undefined at to".into())
        );
        assert_eq!(
            check("search", json!({"query": "x", "limit": 51})),
            Err("Too big: expected number to be <=50 at limit".into())
        );
        assert_eq!(
            check("get_project", json!({"projectId": "p", "offset": -1})),
            Err("Too small: expected number to be >=0 at offset".into())
        );
        let many: Vec<String> = (0..101).map(|i| i.to_string()).collect();
        assert_eq!(
            check("delete_tasks", json!({ "ids": many })),
            Err("Too big: expected array to have <=100 items at ids".into())
        );
    }

    #[test]
    fn defaults_trims_and_ignored_time() {
        assert_eq!(
            check("search", json!({"query": "  milk  "})),
            Ok(json!({"query": "milk", "limit": 20}))
        );
        assert_eq!(
            check(
                "get_agenda",
                json!({"from": "2026-12-01", "to": "2026-12-02"})
            ),
            Ok(
                json!({"from": "2026-12-01", "to": "2026-12-02", "includeOverdue": true, "includeStash": true, "includeDone": false})
            )
        );
        assert_eq!(
            check(
                "create_tasks",
                json!({"tasks": [{"title": "x", "time": "9:30", "durationMinutes": 0}]})
            ),
            Ok(json!({"tasks": [{"title": "x"}]}))
        );
    }

    #[test]
    fn placement_is_validated_like_the_rest_schema() {
        let ok = check(
            "move_tasks",
            json!({"moves": [{"id": "t", "sectionId": "s", "placement": {"kind": "after", "anchorId": "a"}}]}),
        )
        .unwrap();
        let moves: MoveTasks = typed(&ok);
        assert_eq!(
            moves.moves[0].placement,
            Some(Placement::After {
                anchor_id: "a".into()
            })
        );
        assert_eq!(
            check(
                "move_tasks",
                json!({"moves": [{"id": "t", "sectionId": "s", "placement": {"kind": "middle"}}]})
            ),
            Err("Invalid discriminator value. Expected 'first' | 'last' | 'before' | 'after' at moves[0].placement.kind".into())
        );
        assert_eq!(
            check(
                "schedule_tasks",
                json!({"changes": [{"id": "t", "placement": {"kind": "first", "anchorId": "a"}}]})
            ),
            Err("Unrecognized key: \"anchorId\" at changes[0].placement".into())
        );
    }

    #[test]
    fn patches_tell_null_from_absent() {
        let v = check(
            "update_tasks",
            json!({"updates": [{"id": "t", "content": null, "nature": "red"}]}),
        )
        .unwrap();
        let u: UpdateTasks = typed(&v);
        assert_eq!(u.updates[0].content, Patch::Null);
        assert_eq!(u.updates[0].nature, Patch::Value("red".into()));
        assert_eq!(u.updates[0].assignee, Patch::Absent);
    }
}
