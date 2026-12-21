//! The op-script generator: from a seed, a script that exercises every kept
//! tool and REST route, valid calls mostly and errors and limits on
//! purpose. A light model of the space (tasks, sections, projects, folders)
//! keeps most calls meaningful; when it is off, both servers still get the
//! same calls, so it only costs coverage.
//!
//! Every created thing gets a unique title (`t12 milk`, `p3 garden`, …) so
//! its id can be captured from the answer. Nothing generated depends on
//! timing: at most one task changes state per call (done tasks sort by when
//! they were toggled). Scheduling a task to the day it is already on, with
//! `first`, `last` or no placement, is generated too (F2: no deviation any
//! more).

use serde_json::{Map, Value, json};

use crate::script::{FORMAT, Script, Step, Who};

/// SplitMix64: small, fast, and the same everywhere forever.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// `0..n` (`n > 0`).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    /// `lo..=hi`.
    pub fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + self.below((hi - lo + 1) as usize) as i32
    }

    pub fn chance(&mut self, percent: u64) -> bool {
        self.next_u64() % 100 < percent
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        (!items.is_empty()).then(|| &items[self.below(items.len())])
    }
}

/// Title and description words; no two share their first three letters,
/// so a query (a 3–5 letter prefix of one) matches one word only.
const WORDS: &[&str] = &[
    "milk", "garden", "call", "email", "taxes", "book", "clean", "fix", "plan", "read", "write",
    "ship", "bake", "order", "walk", "paint", "report", "review", "pay", "gift", "house",
    "kitchen", "laundry", "music", "needle", "oven", "quiz", "river", "salad", "tickets",
    "umbrella", "visa", "yoga", "zebra", "dentist", "jacket", "lamp", "mirror", "nails", "olives",
    "phone", "sofa",
];

#[derive(Clone, Debug)]
struct TaskM {
    var: String,
    section: String,
    done: bool,
    day: Option<i32>,
    stash: bool,
    alive: bool,
    /// Its section's insert count when it was last marked done.
    done_epoch: u64,
    /// The call that created it, and every searchable word it has had.
    /// Tasks made by one call share a creation time on IWillDo, while the
    /// fork stamps each row with its own `Date.now()`, so a search tie
    /// between them is broken differently (or, in the fork, by timing): no
    /// two tasks of one call ever share a word.
    batch: usize,
    words: Vec<&'static str>,
}

#[derive(Clone, Debug)]
struct SectionM {
    var: String,
    project: String,
    alive: bool,
}

#[derive(Clone, Debug)]
struct NodeM {
    var: String,
    folder: bool,
    parent: Option<String>,
    alive: bool,
}

pub struct Generator {
    rng: Rng,
    steps: Vec<Step>,
    tasks: Vec<TaskM>,
    sections: Vec<SectionM>,
    /// Folders and non-inbox projects (the sidebar tree).
    nodes: Vec<NodeM>,
    counter: usize,
    second_space: bool,
    /// Inserts into each section. The fork keys a section insert after its
    /// last *todo* item with a random jitter, so a task done before an
    /// insert lands at an undefined place among the new ones once it is
    /// reopened (IWillDo keys relative to done tasks too, deviation
    /// `order-3`). Such a task is never reopened.
    epochs: std::collections::BTreeMap<String, u64>,
    /// The current creating call, and the words its tasks use.
    batch: usize,
    batch_words: Vec<&'static str>,
}

fn obj(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

impl Generator {
    fn new(seed: u64, second_space: bool) -> Generator {
        Generator {
            rng: Rng::new(seed),
            steps: Vec::new(),
            tasks: Vec::new(),
            sections: vec![SectionM {
                var: "inbox_s".into(),
                project: "inbox".into(),
                alive: true,
            }],
            nodes: Vec::new(),
            counter: 0,
            second_space,
            epochs: Default::default(),
            batch: 0,
            batch_words: Vec::new(),
        }
    }

    /// Starts a call that creates tasks.
    fn begin_batch(&mut self) {
        self.batch += 1;
        self.batch_words.clear();
    }

    /// A word none of `taken` is.
    fn fresh_word(&mut self, taken: &[&'static str]) -> &'static str {
        let free: Vec<&'static str> = WORDS
            .iter()
            .copied()
            .filter(|w| !taken.contains(w))
            .collect();
        match self.rng.pick(&free) {
            Some(w) => w,
            None => self.rng.pick(WORDS).copied().unwrap_or("milk"),
        }
    }

    /// A word for task `i` that no other task of its call has had.
    fn word_for_task(&mut self, i: usize) -> &'static str {
        let batch = self.tasks[i].batch;
        let taken: Vec<&'static str> = self
            .tasks
            .iter()
            .enumerate()
            .filter(|(j, t)| *j != i && t.batch == batch)
            .flat_map(|(_, t)| t.words.iter().copied())
            .collect();
        let word = self.fresh_word(&taken);
        self.tasks[i].words.push(word);
        word
    }

    fn bump(&mut self, section: &str) {
        *self.epochs.entry(section.to_owned()).or_default() += 1;
    }

    fn epoch(&self, section: &str) -> u64 {
        self.epochs.get(section).copied().unwrap_or_default()
    }

    /// A unique title `<prefix><n> <word>` and its capture name.
    fn title(&mut self, prefix: &str) -> (String, String) {
        self.counter += 1;
        let word = self.rng.pick(WORDS).copied().unwrap_or("x");
        let var = format!("{prefix}{}", self.counter);
        (format!("{var} {word}"), var)
    }

    fn date(&mut self) -> (i32, String) {
        let offset = self.rng.range(-10, 10);
        (offset, day_expr(offset))
    }

    fn who(&mut self) -> Who {
        if self.rng.chance(25) {
            Who::Partner
        } else {
            Who::Owner
        }
    }

    /// Adds `spaceId` (always with a second space; else sometimes).
    fn with_space(&mut self, args: Value) -> Value {
        let mut map = obj(args);
        if self.second_space || self.rng.chance(60) {
            map.insert("spaceId".into(), json!("${space}"));
        }
        Value::Object(map)
    }

    fn mcp(&mut self, tool: &str, args: Value, capture: Vec<(String, String)>) {
        let args = self.with_space(args);
        let who = self.who();
        self.steps.push(Step::Mcp {
            tool: tool.into(),
            who,
            args,
            capture: capture.into_iter().collect(),
        });
    }

    /// REST calls that fail: missing rows, bad bodies, no token.
    fn rest_error(&mut self) {
        let task = self
            .pick_task(false)
            .map_or("${gone_task}".to_owned(), |i| {
                format!("${{{}}}", self.tasks[i].var)
            });
        let move_path = |task: &str| format!("/spaces/${{space}}/tasks/{task}/move");
        let schedule_path = |task: &str| format!("/spaces/${{space}}/tasks/{task}/schedule");
        let (method, path, body) = match self.rng.below(10) {
            0 => (
                "POST",
                move_path("${gone_task}"),
                Some(json!({"projectSectionId": "${inbox_s}", "placement": {"kind": "last"}})),
            ),
            1 => (
                "POST",
                move_path(&task),
                Some(
                    json!({"projectSectionId": "${gone_section}", "placement": {"kind": "first"}}),
                ),
            ),
            2 => (
                "POST",
                move_path(&task),
                Some(json!({"projectSectionId": "", "placement": {"kind": "middle"}, "extra": 1})),
            ),
            3 => (
                "POST",
                schedule_path("${gone_task}"),
                Some(json!({"date": "${today}"})),
            ),
            4 => (
                "POST",
                schedule_path(&task),
                Some(json!({"date": "2026-02-30", "time": "9:00"})),
            ),
            5 => (
                "POST",
                schedule_path(&task),
                Some(
                    json!({"date": "${today+1}", "placement": {"kind": "after", "anchorId": "${gone_task}"}}),
                ),
            ),
            6 => ("POST", schedule_path(&task), None),
            7 => (
                "GET",
                "/spaces/${space}/daily-lists/2026-13-01/items".to_owned(),
                None,
            ),
            8 => (
                "GET",
                "/spaces/${space}/daily-lists/${today}/items?state=maybe".to_owned(),
                None,
            ),
            _ => (
                "GET",
                "/spaces/${space}/sections/${gone_section}/items".to_owned(),
                None,
            ),
        };
        let who = if self.rng.chance(20) {
            Who::Nobody
        } else {
            self.who()
        };
        self.steps.push(Step::Rest {
            method: method.into(),
            path,
            who,
            body,
            capture: Default::default(),
        });
    }

    fn rest(&mut self, method: &str, path: String, body: Option<Value>) {
        let who = self.who();
        self.steps.push(Step::Rest {
            method: method.into(),
            path,
            who,
            body,
            capture: Default::default(),
        });
    }

    fn alive_tasks(&self) -> Vec<usize> {
        (0..self.tasks.len())
            .filter(|&i| self.tasks[i].alive)
            .collect()
    }

    fn alive_sections(&self) -> Vec<usize> {
        (0..self.sections.len())
            .filter(|&i| self.sections[i].alive)
            .collect()
    }

    fn pick_task(&mut self, todo_only: bool) -> Option<usize> {
        let candidates: Vec<usize> = self
            .alive_tasks()
            .into_iter()
            .filter(|&i| !todo_only || !self.tasks[i].done)
            .collect();
        self.rng.pick(&candidates).copied()
    }

    fn pick_section(&mut self) -> Option<usize> {
        let alive = self.alive_sections();
        self.rng.pick(&alive).copied()
    }

    /// A task draft (`create_tasks` / nested), registered in the model as
    /// living in `section` once the call succeeds.
    fn task_draft(&mut self, section: Option<&str>) -> (Value, TaskM, (String, String)) {
        let taken = self.batch_words.clone();
        let word = self.fresh_word(&taken);
        self.batch_words.push(word);
        self.counter += 1;
        let var = format!("t{}", self.counter);
        let title = format!("{var} {word}");
        let mut draft = Map::new();
        draft.insert("title".into(), json!(title));
        let mut task = TaskM {
            var: var.clone(),
            section: section.unwrap_or("inbox_s").to_owned(),
            done: false,
            day: None,
            stash: false,
            alive: true,
            done_epoch: 0,
            batch: self.batch,
            words: vec![word],
        };
        if self.rng.chance(40) {
            let (offset, expr) = self.date();
            draft.insert("date".into(), json!(expr));
            task.day = Some(offset);
            if self.rng.chance(8) {
                // Accepted and ignored (times are cut).
                draft.insert("time".into(), json!("09:30"));
            }
        }
        if self.rng.chance(25) {
            draft.insert("stash".into(), json!(true));
            task.stash = true;
        }
        if self.rng.chance(50) {
            let nature = *self.rng.pick(&["red", "green", "unknown"]).unwrap();
            draft.insert("nature".into(), json!(nature));
        }
        if self.rng.chance(25) {
            let items: Vec<String> = (0..self.rng.range(1, 3))
                .map(|i| format!("item {i} {}", self.rng.pick(WORDS).unwrap()))
                .collect();
            draft.insert("checklist".into(), json!(items));
        }
        if self.rng.chance(20) {
            let taken = self.batch_words.clone();
            let word = self.fresh_word(&taken);
            self.batch_words.push(word);
            task.words.push(word);
            draft.insert("content".into(), json!(format!("about {word}")));
        }
        if self.rng.chance(5) {
            draft.insert("durationMinutes".into(), json!(30));
        }
        (Value::Object(draft), task, (var, title))
    }

    fn create_tasks(&mut self) {
        self.begin_batch();
        let n = if self.rng.chance(10) {
            self.rng.range(5, 8)
        } else {
            self.rng.range(1, 3)
        };
        let mut drafts = Vec::new();
        let mut tasks = Vec::new();
        let mut capture = Vec::new();
        for _ in 0..n {
            let section = if self.rng.chance(60) {
                self.pick_section().map(|i| self.sections[i].var.clone())
            } else {
                None
            };
            let (mut draft, task, cap) = self.task_draft(section.as_deref());
            if let Some(s) = &section {
                draft["sectionId"] = json!(format!("${{{s}}}"));
            }
            drafts.push(draft);
            tasks.push(task);
            capture.push(cap);
        }
        let fails = self.rng.chance(8);
        if fails {
            let at = self.rng.below(drafts.len());
            drafts[at]["sectionId"] = json!("${gone_section}");
        }
        self.mcp("create_tasks", json!({ "tasks": drafts }), capture);
        for task in &tasks {
            self.bump(&task.section.clone());
        }
        if !fails {
            self.tasks.extend(tasks);
        }
    }

    fn update_tasks(&mut self) {
        let n = self.rng.range(1, 3);
        let mut updates = Vec::new();
        let mut toggled = false;
        let mut changes = Vec::new();
        for _ in 0..n {
            let Some(i) = self.pick_task(false) else {
                break;
            };
            let mut u = Map::new();
            u.insert("id".into(), json!(format!("${{{}}}", self.tasks[i].var)));
            if self.rng.chance(30) {
                self.counter += 1;
                let word = self.word_for_task(i);
                let title = format!("{}r{} {word}", self.tasks[i].var, self.counter);
                u.insert("title".into(), json!(title));
            }
            if self.rng.chance(20) {
                let content = if self.rng.chance(30) {
                    Value::Null
                } else {
                    json!(format!("note {}", self.word_for_task(i)))
                };
                u.insert("content".into(), content);
            }
            let task = &self.tasks[i];
            let reopen_ok = !task.done || self.epoch(&task.section) == task.done_epoch;
            if !toggled && reopen_ok && self.rng.chance(35) {
                toggled = true;
                let done = !self.tasks[i].done;
                u.insert("state".into(), json!(if done { "done" } else { "todo" }));
                changes.push((i, done));
            }
            if self.rng.chance(30) {
                let nature = match self.rng.below(4) {
                    0 => json!("red"),
                    1 => json!("green"),
                    2 => json!("unknown"),
                    _ => Value::Null,
                };
                u.insert("nature".into(), nature);
            }
            if self.rng.chance(25) {
                let who = *self
                    .rng
                    .pick(&["${email.owner}", "${email.partner}", "null"])
                    .unwrap();
                let value = if who == "null" {
                    Value::Null
                } else {
                    json!(who)
                };
                u.insert("assignee".into(), value);
            }
            updates.push(Value::Object(u));
        }
        if updates.is_empty() {
            return;
        }
        let fails = self.rng.chance(10);
        if fails {
            let bad = match self.rng.below(3) {
                0 => json!({"id": "${gone_task}", "title": "never"}),
                1 => json!({"id": updates[0]["id"], "assignee": "nobody@example.test"}),
                _ => json!({"id": updates[0]["id"], "assignee": "not-an-email"}),
            };
            updates.push(bad);
        }
        self.mcp("update_tasks", json!({ "updates": updates }), Vec::new());
        if !fails {
            for (i, done) in changes {
                self.tasks[i].done = done;
                self.tasks[i].done_epoch = self.epoch(&self.tasks[i].section.clone());
            }
        }
    }

    fn schedule_tasks(&mut self) {
        let n = self.rng.range(1, 3);
        let mut changes = Vec::new();
        let mut effects = Vec::new();
        let mut fails = false;
        for _ in 0..n {
            let Some(i) = self.pick_task(false) else {
                break;
            };
            let mut c = Map::new();
            c.insert("id".into(), json!(format!("${{{}}}", self.tasks[i].var)));
            let mut day = self.tasks[i].day;
            let mut stash = self.tasks[i].stash;
            match self.rng.below(10) {
                0..=4 => {
                    let (offset, expr) = self.date();
                    c.insert("date".into(), json!(expr));
                    day = Some(offset);
                }
                5 | 6 => {
                    c.insert("date".into(), Value::Null);
                    day = None;
                }
                _ => {}
            }
            if !c.contains_key("date") || self.rng.chance(30) {
                let on = self.rng.chance(60);
                if on && self.tasks[i].done {
                    fails = true;
                }
                c.insert("stash".into(), json!(on));
                stash = on;
            }
            changes.push(Value::Object(c));
            effects.push((i, day, stash));
        }
        if changes.is_empty() {
            return;
        }
        if self.rng.chance(5) {
            changes.push(json!({"id": changes[0]["id"]}));
            fails = true;
        }
        self.mcp("schedule_tasks", json!({ "changes": changes }), Vec::new());
        if !fails {
            for (i, day, stash) in effects {
                self.tasks[i].day = day;
                self.tasks[i].stash = stash;
            }
        }
    }

    fn move_tasks(&mut self) {
        let todo_only = !self.rng.chance(10);
        let (Some(i), Some(s)) = (self.pick_task(todo_only), self.pick_section()) else {
            return;
        };
        let missing = self.rng.chance(8);
        let section = if missing {
            "${gone_section}".to_owned()
        } else {
            format!("${{{}}}", self.sections[s].var)
        };
        let moves = json!([{"id": format!("${{{}}}", self.tasks[i].var), "sectionId": section}]);
        self.mcp("move_tasks", json!({ "moves": moves }), Vec::new());
        self.bump(&self.sections[s].var.clone());
        if !missing && !self.tasks[i].done {
            self.tasks[i].section = self.sections[s].var.clone();
        }
    }

    fn delete_tasks(&mut self) {
        let Some(i) = self.pick_task(false) else {
            return;
        };
        let fails = self.rng.chance(10);
        let mut ids = vec![json!(format!("${{{}}}", self.tasks[i].var))];
        if fails {
            ids.push(json!("${gone_task}"));
        }
        self.mcp("delete_tasks", json!({ "ids": ids }), Vec::new());
        if !fails {
            self.tasks[i].alive = false;
        }
    }

    /// A folder or project the node `var` may go under (not itself or its
    /// descendants), or `None` for the top level.
    fn tree_parent(&mut self, var: Option<&str>, folders_only: bool) -> Option<String> {
        let candidates: Vec<String> = self
            .nodes
            .iter()
            .filter(|n| n.alive && (!folders_only || n.folder))
            .filter(|n| var.is_none_or(|v| !self.within(&n.var, v)))
            .map(|n| n.var.clone())
            .collect();
        self.rng.pick(&candidates).cloned()
    }

    /// Whether `node` is `ancestor` or below it.
    fn within(&self, node: &str, ancestor: &str) -> bool {
        let mut current = Some(node.to_owned());
        let mut hops = 0;
        while let Some(c) = current {
            if c == ancestor {
                return true;
            }
            hops += 1;
            if hops > 64 {
                return false;
            }
            current = self
                .nodes
                .iter()
                .find(|n| n.var == c)
                .and_then(|n| n.parent.clone());
        }
        false
    }

    /// A project draft with sections and tasks; returns the draft, the
    /// captures and the model rows to add on success.
    #[allow(clippy::type_complexity)]
    fn project_draft(
        &mut self,
        explicit_sections: bool,
    ) -> (
        Value,
        Vec<(String, String)>,
        String,
        Vec<SectionM>,
        Vec<TaskM>,
    ) {
        let (title, var) = self.title("p");
        let mut draft = Map::new();
        draft.insert("title".into(), json!(title));
        if self.rng.chance(30) {
            draft.insert("icon".into(), json!("🌱"));
        }
        let mut capture = vec![(var.clone(), title)];
        let mut sections = Vec::new();
        let mut tasks = Vec::new();
        if explicit_sections {
            let mut drafts = Vec::new();
            for _ in 0..self.rng.range(1, 3) {
                let (stitle, svar) = self.title("s");
                let mut sdraft = Map::new();
                sdraft.insert("title".into(), json!(stitle));
                let mut tdrafts = Vec::new();
                for _ in 0..self.rng.range(0, 2) {
                    let (tdraft, task, cap) = self.task_draft(Some(&svar));
                    tdrafts.push(tdraft);
                    tasks.push(task);
                    capture.push(cap);
                }
                if !tdrafts.is_empty() {
                    sdraft.insert("tasks".into(), json!(tdrafts));
                }
                drafts.push(Value::Object(sdraft));
                capture.push((svar.clone(), stitle));
                sections.push(SectionM {
                    var: svar,
                    project: var.clone(),
                    alive: true,
                });
            }
            draft.insert("sections".into(), json!(drafts));
        }
        (Value::Object(draft), capture, var, sections, tasks)
    }

    fn create_project(&mut self) {
        self.begin_batch();
        let explicit = self.rng.chance(60);
        let (mut draft, mut capture, var, mut sections, tasks) = self.project_draft(explicit);
        let parent = if self.rng.chance(30) {
            self.tree_parent(None, false)
        } else {
            None
        };
        if let Some(p) = &parent {
            draft["parentId"] = json!(format!("${{{p}}}"));
        }
        let fails = self.rng.chance(5);
        if fails {
            draft["parentId"] = json!("${gone_folder}");
        }
        if !explicit {
            for name in ["Week", "Month", "Ideas"] {
                self.counter += 1;
                let svar = format!("s{}", self.counter);
                capture.push((svar.clone(), format!("## {name}")));
                sections.push(SectionM {
                    var: svar,
                    project: var.clone(),
                    alive: true,
                });
            }
        } else {
            for (svar, needle) in capture.iter_mut() {
                if sections.iter().any(|s| &s.var == svar) {
                    *needle = format!("## {needle}");
                }
            }
        }
        // The project's own header line.
        capture[0].1 = format!("# {}", capture[0].1);
        self.mcp("create_project", draft, capture);
        if !fails {
            self.nodes.push(NodeM {
                var,
                folder: false,
                parent,
                alive: true,
            });
            self.sections.extend(sections);
            for task in &tasks {
                self.bump(&task.section.clone());
            }
            self.tasks.extend(tasks);
        }
    }

    fn create_folder(&mut self) {
        self.begin_batch();
        let (title, var) = self.title("f");
        let mut draft = Map::new();
        draft.insert("title".into(), json!(title));
        let mut capture = vec![(var.clone(), format!("folder: {title}"))];
        let parent = if self.rng.chance(30) {
            self.tree_parent(None, false)
        } else {
            None
        };
        if let Some(p) = &parent {
            draft.insert("parentId".into(), json!(format!("${{{p}}}")));
        }
        let mut projects = Vec::new();
        let mut nodes = vec![NodeM {
            var: var.clone(),
            folder: true,
            parent,
            alive: true,
        }];
        let mut sections = Vec::new();
        if self.rng.chance(50) {
            for _ in 0..self.rng.range(1, 2) {
                let (pdraft, pcapture, pvar, psections, _tasks) = self.project_draft(true);
                projects.push(pdraft);
                // Projects and sections show in the tree; tasks don't.
                for (name, needle) in pcapture {
                    if name == pvar {
                        capture.push((name, needle));
                    } else if psections.iter().any(|s| s.var == name) {
                        capture.push((name, format!("section: {needle}")));
                    }
                }
                nodes.push(NodeM {
                    var: pvar,
                    folder: false,
                    parent: Some(var.clone()),
                    alive: true,
                });
                sections.extend(psections);
            }
            draft.insert("projects".into(), json!(projects));
        }
        self.mcp("create_folder", Value::Object(draft), capture);
        self.nodes.extend(nodes);
        self.sections.extend(sections);
    }

    fn update_tree(&mut self, folders: bool) {
        let candidates: Vec<usize> = (0..self.nodes.len())
            .filter(|&i| self.nodes[i].alive && self.nodes[i].folder == folders)
            .collect();
        let tool = if folders {
            "update_folders"
        } else {
            "update_projects"
        };
        let Some(&i) = self.rng.pick(&candidates) else {
            if !folders && self.rng.chance(50) {
                // Renaming the inbox is allowed; moving it is not.
                let parent = if self.rng.chance(50) {
                    json!({"id": "${inbox}", "title": "Inbox"})
                } else {
                    json!({"id": "${inbox}", "parentId": null})
                };
                self.mcp(tool, json!({ "updates": [parent] }), Vec::new());
            }
            return;
        };
        let var = self.nodes[i].var.clone();
        let mut u = Map::new();
        u.insert("id".into(), json!(format!("${{{var}}}")));
        if self.rng.chance(50) {
            let (title, _) = self.title(&format!("{var}r"));
            u.insert("title".into(), json!(title));
        }
        if !folders && self.rng.chance(30) {
            u.insert("icon".into(), json!("🚀"));
        }
        let mut new_parent = self.nodes[i].parent.clone();
        let mut fails = false;
        if self.rng.chance(60) {
            if self.rng.chance(10) {
                // Into itself.
                u.insert("parentId".into(), json!(format!("${{{var}}}")));
                fails = true;
            } else if self.rng.chance(30) {
                u.insert("parentId".into(), Value::Null);
                new_parent = None;
            } else if let Some(p) = self.tree_parent(Some(&var), false) {
                u.insert("parentId".into(), json!(format!("${{{p}}}")));
                new_parent = Some(p);
            }
        }
        if u.len() == 1 {
            fails = true; // nothing to change
        }
        self.mcp(tool, json!({ "updates": [Value::Object(u)] }), Vec::new());
        if !fails {
            self.nodes[i].parent = new_parent;
        }
    }

    fn delete_tree(&mut self, folders: bool) {
        let candidates: Vec<usize> = (0..self.nodes.len())
            .filter(|&i| self.nodes[i].alive && self.nodes[i].folder == folders)
            .collect();
        let Some(&i) = self.rng.pick(&candidates) else {
            if !folders {
                self.mcp("delete_projects", json!({"ids": ["${inbox}"]}), Vec::new());
            }
            return;
        };
        let var = self.nodes[i].var.clone();
        let parent = self.nodes[i].parent.clone();
        let tool = if folders {
            "delete_folders"
        } else {
            "delete_projects"
        };
        self.mcp(tool, json!({ "ids": [format!("${{{var}}}")] }), Vec::new());
        self.nodes[i].alive = false;
        for n in &mut self.nodes {
            if n.parent.as_deref() == Some(var.as_str()) {
                n.parent = parent.clone();
            }
        }
        if !folders {
            let dead: Vec<String> = self
                .sections
                .iter_mut()
                .filter(|s| s.project == var)
                .map(|s| {
                    s.alive = false;
                    s.var.clone()
                })
                .collect();
            for t in &mut self.tasks {
                if dead.contains(&t.section) {
                    t.alive = false;
                }
            }
        }
    }

    fn read(&mut self) {
        match self.rng.below(10) {
            0 | 1 => self.mcp("list_projects", json!({}), Vec::new()),
            2 | 3 => {
                let projects: Vec<String> = std::iter::once("inbox".to_owned())
                    .chain(
                        self.nodes
                            .iter()
                            .filter(|n| n.alive && !n.folder)
                            .map(|n| n.var.clone()),
                    )
                    .collect();
                let project = self.rng.pick(&projects).cloned().unwrap();
                let mut args = json!({"projectId": format!("${{{project}}}")});
                if self.rng.chance(25) {
                    let sections: Vec<String> = self
                        .sections
                        .iter()
                        .filter(|s| s.alive && s.project == project)
                        .map(|s| s.var.clone())
                        .collect();
                    if let Some(s) = self.rng.pick(&sections) {
                        args["sectionId"] = json!(format!("${{{s}}}"));
                        args["offset"] = json!(self.rng.below(3));
                    }
                }
                self.mcp("get_project", args, Vec::new());
            }
            4..=6 => {
                let from = self.rng.range(-8, 4);
                let span = if self.rng.chance(5) {
                    63
                } else {
                    self.rng.range(1, 14)
                };
                let mut args = json!({"from": day_expr(from), "to": day_expr(from + span - 1)});
                for flag in ["includeOverdue", "includeStash", "includeDone"] {
                    if self.rng.chance(30) {
                        args[flag] = json!(self.rng.chance(50));
                    }
                }
                self.mcp("get_agenda", args, Vec::new());
            }
            7 | 8 => {
                let alive = self.alive_tasks();
                let mut ids: Vec<Value> = (0..self.rng.range(1, 4))
                    .filter_map(|_| self.rng.pick(&alive).copied())
                    .map(|i| json!(format!("${{{}}}", self.tasks[i].var)))
                    .collect();
                if ids.is_empty() || self.rng.chance(20) {
                    ids.push(json!("missing"));
                }
                self.mcp("get_items", json!({ "ids": ids }), Vec::new());
            }
            _ => {
                let word = self.rng.pick(WORDS).unwrap();
                let query = &word[..word.len().min(3 + self.rng.below(3))];
                let mut args = json!({ "query": query });
                if self.rng.chance(30) {
                    args["limit"] = json!(self.rng.range(1, 5));
                }
                self.mcp("search", args, Vec::new());
            }
        }
    }

    fn rest_call(&mut self) {
        match self.rng.below(9) {
            0 => self.rest("GET", "/spaces".into(), None),
            1 | 2 => {
                let todo_only = !self.rng.chance(10);
                let (Some(i), Some(s)) = (self.pick_task(todo_only), self.pick_section()) else {
                    return;
                };
                let target = self.sections[s].var.clone();
                let siblings: Vec<String> = self
                    .tasks
                    .iter()
                    .filter(|t| {
                        t.alive && !t.done && t.section == target && t.var != self.tasks[i].var
                    })
                    .map(|t| t.var.clone())
                    .collect();
                let placement = match (self.rng.below(4), self.rng.pick(&siblings)) {
                    (0, _) | (_, None) => json!({"kind": "first"}),
                    (1, _) => json!({"kind": "last"}),
                    (2, Some(a)) => json!({"kind": "before", "anchorId": format!("${{{a}}}")}),
                    (_, Some(a)) => json!({"kind": "after", "anchorId": format!("${{{a}}}")}),
                };
                let path = format!("/spaces/${{space}}/tasks/${{{}}}/move", self.tasks[i].var);
                self.rest(
                    "POST",
                    path,
                    Some(json!({"projectSectionId": format!("${{{target}}}"), "placement": placement})),
                );
                self.bump(&target);
                if !self.tasks[i].done {
                    self.tasks[i].section = target;
                }
            }
            3 | 4 => {
                let Some(i) = self.pick_task(false) else {
                    return;
                };
                let (offset, expr) = self.date();
                let same_day = self.tasks[i].day == Some(offset);
                let siblings: Vec<String> = self
                    .tasks
                    .iter()
                    .filter(|t| t.alive && t.day == Some(offset) && t.var != self.tasks[i].var)
                    .map(|t| t.var.clone())
                    .collect();
                let mut body = json!({ "date": expr });
                match (self.rng.below(4), self.rng.pick(&siblings)) {
                    (0, Some(a)) => {
                        body["placement"] =
                            json!({"kind": "before", "anchorId": format!("${{{a}}}")})
                    }
                    (1, Some(a)) => {
                        body["placement"] =
                            json!({"kind": "after", "anchorId": format!("${{{a}}}")})
                    }
                    (2, _) => body["placement"] = json!({"kind": "first"}),
                    (3, _) if same_day => body["placement"] = json!({"kind": "last"}),
                    _ => {}
                }
                let path = format!(
                    "/spaces/${{space}}/tasks/${{{}}}/schedule",
                    self.tasks[i].var
                );
                self.rest("POST", path, Some(body));
                self.tasks[i].day = Some(offset);
            }
            5 | 6 => {
                let (_, expr) = self.date();
                let query = if self.rng.chance(30) {
                    "?state=done"
                } else {
                    ""
                };
                self.rest(
                    "GET",
                    format!("/spaces/${{space}}/daily-lists/{expr}/items{query}"),
                    None,
                );
            }
            _ => {
                let Some(s) = self.pick_section() else {
                    return;
                };
                let query = if self.rng.chance(30) {
                    "?taskState=done"
                } else {
                    ""
                };
                let path = format!(
                    "/spaces/${{space}}/sections/${{{}}}/items{query}",
                    self.sections[s].var
                );
                self.rest("GET", path, None);
            }
        }
    }

    fn error_call(&mut self) {
        if self.rng.chance(40) {
            return self.rest_error();
        }
        match self.rng.below(12) {
            0 => self.mcp("create_tasks", json!({"tasks": []}), Vec::new()),
            1 => self.mcp("create_tasks", json!({"tasks": [{"title": "  "}]}), Vec::new()),
            2 => self.mcp(
                "create_tasks",
                json!({"tasks": [{"title": "x", "date": "2026-02-30", "nature": "blue"}]}),
                Vec::new(),
            ),
            3 => self.mcp("search", json!({"query": "x", "limit": 51}), Vec::new()),
            4 => self.mcp("get_project", json!({"projectId": "p", "offset": -1}), Vec::new()),
            5 => {
                let ids: Vec<String> = (0..101).map(|i| format!("id-{i}")).collect();
                self.mcp("delete_tasks", json!({ "ids": ids }), Vec::new());
            }
            6 => self.mcp("get_agenda", json!({"from": "${today}"}), Vec::new()),
            7 => self.mcp("nope_tool", json!({}), Vec::new()),
            8 => self.raw(
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
                &[("content-type", "application/json"), ("accept", "application/json")],
            ),
            9 => self.raw(
                r#"[{"jsonrpc":"2.0","id":1,"method":"ping"},{"jsonrpc":"2.0","method":"notifications/initialized"},{"jsonrpc":"2.0","id":2,"method":"resources/list"}]"#,
                &[("content-type", "application/json"), ("accept", crate::exec::MCP_ACCEPT)],
            ),
            10 => self.raw(
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                &[("content-type", "application/json"), ("accept", crate::exec::MCP_ACCEPT)],
            ),
            _ => self.raw(
                "{oops",
                &[("content-type", "application/json"), ("accept", crate::exec::MCP_ACCEPT)],
            ),
        }
    }

    fn raw(&mut self, body: &str, headers: &[(&str, &str)]) {
        let who = if self.rng.chance(15) {
            Who::Nobody
        } else {
            Who::Owner
        };
        self.steps.push(Step::Raw {
            who,
            body: body.to_owned(),
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        });
    }

    /// Reads that show the whole space, so the final states are compared.
    fn sweep(&mut self) {
        self.mcp("list_projects", json!({}), Vec::new());
        let projects: Vec<String> = std::iter::once("inbox".to_owned())
            .chain(
                self.nodes
                    .iter()
                    .filter(|n| n.alive && !n.folder)
                    .map(|n| n.var.clone()),
            )
            .collect();
        for p in projects {
            self.mcp(
                "get_project",
                json!({"projectId": format!("${{{p}}}")}),
                Vec::new(),
            );
        }
        self.mcp(
            "get_agenda",
            json!({"from": day_expr(-12), "to": day_expr(12), "includeDone": true}),
            Vec::new(),
        );
        let ids: Vec<Value> = self
            .tasks
            .iter()
            .filter(|t| t.alive)
            .take(50)
            .map(|t| json!(format!("${{{}}}", t.var)))
            .collect();
        if !ids.is_empty() {
            self.mcp("get_items", json!({ "ids": ids }), Vec::new());
        }
    }
}

fn day_expr(offset: i32) -> String {
    match offset {
        0 => "${today}".to_owned(),
        n if n > 0 => format!("${{today+{n}}}"),
        n => format!("${{today{n}}}"),
    }
}

/// The script for `case` of a run seeded with `seed`.
pub fn generate(seed: u64, case: u64) -> Script {
    let mixed = seed ^ case.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut probe = Rng::new(mixed);
    let second_space = probe.chance(10);
    let mut g = Generator::new(mixed.rotate_left(17), second_space);
    // Learn the inbox's ids.
    let list = g.with_space(json!({}));
    g.steps.push(Step::Mcp {
        tool: "list_projects".into(),
        who: Who::Owner,
        args: list,
        capture: [
            ("inbox".to_owned(), "- Inbox".to_owned()),
            ("inbox_s".to_owned(), "section: Inbox".to_owned()),
        ]
        .into_iter()
        .collect(),
    });
    if second_space {
        // Without spaceId the call is ambiguous.
        g.steps.push(Step::Mcp {
            tool: "list_projects".into(),
            who: Who::Owner,
            args: json!({}),
            capture: Default::default(),
        });
    }
    let steps = g.rng.range(12, 36);
    for _ in 0..steps {
        match g.rng.below(100) {
            0..=17 => g.create_tasks(),
            18..=27 => g.update_tasks(),
            28..=37 => g.schedule_tasks(),
            38..=42 => g.move_tasks(),
            43..=45 => g.delete_tasks(),
            46..=50 => g.create_project(),
            51..=53 => g.create_folder(),
            54..=57 => g.update_tree(false),
            58..=60 => g.update_tree(true),
            61 | 62 => g.delete_tree(false),
            63 | 64 => g.delete_tree(true),
            65..=80 => g.read(),
            81..=93 => g.rest_call(),
            _ => g.error_call(),
        }
    }
    let sweep_from = g.steps.len();
    g.sweep();
    Script {
        format: FORMAT.to_owned(),
        seed,
        case,
        second_space,
        steps: g.steps,
        sweep_from,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_seed_gives_the_same_script() {
        assert_eq!(generate(7, 3), generate(7, 3));
        assert_ne!(generate(7, 3), generate(7, 4));
    }

    #[test]
    fn scripts_cover_every_kept_tool_and_route() {
        let mut tools = std::collections::BTreeSet::new();
        let mut routes = std::collections::BTreeSet::new();
        for case in 0..200 {
            for step in generate(1, case).steps {
                match step {
                    Step::Mcp { tool, .. } => {
                        tools.insert(tool);
                    }
                    Step::Rest { method, path, .. } => {
                        let route = path
                            .split('/')
                            .rfind(|p| !p.starts_with("${"))
                            .map(|l| l.split('?').next().unwrap_or(l).to_owned());
                        routes.insert(format!("{method} {}", route.unwrap_or_default()));
                    }
                    Step::Raw { .. } => {
                        routes.insert("raw".to_owned());
                    }
                }
            }
        }
        let kept =
            serde_json::from_str::<Value>(include_str!("../../server/src/mcp/tools.json")).unwrap();
        for tool in kept.as_array().unwrap() {
            assert!(tools.contains(tool["name"].as_str().unwrap()), "{tool}");
        }
        for route in [
            "GET spaces",
            "POST move",
            "POST schedule",
            "GET items",
            "raw",
        ] {
            assert!(routes.contains(route), "{route}: {routes:?}");
        }
    }
}
