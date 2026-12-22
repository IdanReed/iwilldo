//! The scenario every participant follows (the Android test,
//! `MultiDeviceE2eTest.kt`, carries its own part and the final state):
//! who creates what, who edits what, and the state everyone must end in.
//!
//! Every title has a word of its own (search finds exactly one task), and
//! every task is created scheduled today, so the plan's today column shows
//! it in every shell.

use iwilldo_domain::{LocalDate, SpaceData, TaskState};

/// The participants, in the order they act.
pub const LAPTOP: &str = "laptop";
pub const BOB: &str = "bob";
pub const TUI: &str = "tui";
pub const GUI: &str = "gui";
pub const ANDROID: &str = "android";
pub const ALL: [&str; 5] = [LAPTOP, BOB, TUI, GUI, ANDROID];

/// Each participant's two tasks (phase 1).
pub fn tasks_of(who: &str) -> [&'static str; 2] {
    match who {
        LAPTOP => ["Laptop anchovy", "Laptop basil"],
        BOB => ["Bob cabbage", "Bob dill"],
        TUI => ["Tui eggplant", "Tui fennel"],
        GUI => ["Gui garlic", "Gui hummus"],
        ANDROID => ["Android ice", "Android jam"],
        other => panic!("no participant {other}"),
    }
}

/// Who created `title`.
pub fn owner(title: &str) -> &'static str {
    ALL.into_iter()
        .find(|w| tasks_of(w).contains(&title))
        .unwrap_or_else(|| panic!("nobody creates {title:?}"))
}

/// The template the laptop makes (daily) and the phone edits (every 2
/// days).
pub const TEMPLATE: &str = "Laptop kale";
pub const FIRST_RULE: &str = "FREQ=DAILY;INTERVAL=1";
pub const EDITED_RULE: &str = "FREQ=DAILY;INTERVAL=2";

/// The last task, created by the laptop once every host participant holds
/// the final state: the phone's signal to sync a last time and stop.
pub const MARKER: &str = "Laptop zucchini";

/// Days counted from the host's today.
#[derive(Clone, Copy, Debug)]
pub struct Days {
    pub today: LocalDate,
}

impl Days {
    pub fn d(self, n: i32) -> LocalDate {
        self.today.add_days(n)
    }
}

/// An edit on someone else's task.
#[derive(Clone, Debug)]
pub enum Edit {
    Toggle(&'static str),
    Trash(&'static str),
    Restore(&'static str),
    /// Onto the day `n` days from today.
    Move(&'static str, i32),
}

impl Edit {
    pub fn target(&self) -> &'static str {
        match self {
            Edit::Toggle(t) | Edit::Trash(t) | Edit::Restore(t) | Edit::Move(t, _) => t,
        }
    }
}

/// Every participant's phase-2 edits, in the order each makes them.
pub fn edits_of(who: &str) -> Vec<Edit> {
    use Edit::*;
    match who {
        LAPTOP => vec![Toggle("Tui eggplant"), Move("Android ice", 2)],
        BOB => vec![Trash("Laptop basil"), Move("Tui fennel", 3)],
        // The TUI's date picker: "Tomorrow".
        TUI => vec![
            Toggle("Bob cabbage"),
            Trash("Android jam"),
            Move("Laptop anchovy", 1),
        ],
        GUI => vec![Toggle("Tui fennel"), Move("Gui hummus", 1)],
        // In MultiDeviceE2eTest.kt; it also makes the template repeat every
        // 2 days.
        ANDROID => vec![
            Move("Gui garlic", 2),
            Toggle("Gui garlic"),
            Trash("Bob dill"),
            Restore("Bob dill"),
        ],
        other => panic!("no participant {other}"),
    }
}

/// What a task must be at the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Trashed,
    /// On the day `n` days from today, done or not.
    Live {
        day: i32,
        done: bool,
    },
}

/// The end state of the tasks of the participants in `parts`, after the
/// edits of the participants in `parts` (a subset runs while iterating).
pub fn expected(parts: &[&str]) -> Vec<(&'static str, End)> {
    let mut out: Vec<(&'static str, End)> = Vec::new();
    for who in ALL.into_iter().filter(|w| parts.contains(w)) {
        for title in tasks_of(who) {
            out.push((
                title,
                End::Live {
                    day: 0,
                    done: false,
                },
            ));
        }
    }
    for editor in ALL.into_iter().filter(|w| parts.contains(w)) {
        for edit in edits_of(editor) {
            let Some((_, end)) = out.iter_mut().find(|(t, _)| *t == edit.target()) else {
                continue;
            };
            *end = match (edit, *end) {
                (Edit::Trash(_), _) => End::Trashed,
                (Edit::Restore(_), End::Trashed) => End::Live {
                    day: 0,
                    done: false,
                },
                (Edit::Toggle(_), End::Live { day, done }) => End::Live { day, done: !done },
                (Edit::Move(_, n), End::Live { done, .. }) => End::Live { day: n, done },
                (_, end) => end,
            };
        }
    }
    out
}

/// Whether `data` (a materialised space) holds the end state of `parts`;
/// else what differs. With `marker`, the marker task too.
pub fn check_final(
    data: &SpaceData,
    days: Days,
    marker: bool,
    parts: &[&str],
) -> Result<(), String> {
    let mut problems = Vec::new();
    for (title, end) in expected(parts) {
        let tasks: Vec<_> = data
            .tasks
            .values()
            .filter(|t| t.title == title && t.template.is_none())
            .collect();
        let [task] = tasks.as_slice() else {
            problems.push(format!("{title}: {} tasks", tasks.len()));
            continue;
        };
        let now = match (task.trashed_at.is_some(), &task.day) {
            (true, _) => End::Trashed,
            (false, Some(day)) => End::Live {
                day: days.today.days_until(day.date),
                done: task.state == TaskState::Done,
            },
            (false, None) => {
                problems.push(format!("{title}: unscheduled"));
                continue;
            }
        };
        if now != end {
            problems.push(format!("{title}: {now:?}, want {end:?}"));
        }
    }
    if parts.contains(&LAPTOP) {
        let rule = if parts.contains(&ANDROID) {
            EDITED_RULE
        } else {
            FIRST_RULE
        };
        let templates: Vec<_> = data
            .templates
            .values()
            .filter(|t| t.title == TEMPLATE)
            .collect();
        match templates.as_slice() {
            [t] if t.rule == rule => {}
            [t] => problems.push(format!("{TEMPLATE}: rule {:?}, want {rule:?}", t.rule)),
            other => problems.push(format!("{TEMPLATE}: {} templates", other.len())),
        }
    }
    // Each template instance exists once per date.
    let mut instances: Vec<LocalDate> = data
        .tasks
        .values()
        .filter_map(|t| t.template.map(|l| l.date))
        .collect();
    let all = instances.len();
    instances.sort();
    instances.dedup();
    if instances.len() != all {
        problems.push(format!(
            "duplicate template instances: {all} for {} dates",
            instances.len()
        ));
    }
    if marker && !data.tasks.values().any(|t| t.title == MARKER) {
        problems.push(format!("no {MARKER}"));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MultiDeviceE2eTest.kt's FINAL table is this.
    #[test]
    fn the_end_state_with_everyone() {
        use End::*;
        assert_eq!(
            expected(&ALL),
            vec![
                (
                    "Laptop anchovy",
                    Live {
                        day: 1,
                        done: false
                    }
                ),
                ("Laptop basil", Trashed),
                ("Bob cabbage", Live { day: 0, done: true }),
                (
                    "Bob dill",
                    Live {
                        day: 0,
                        done: false
                    }
                ),
                ("Tui eggplant", Live { day: 0, done: true }),
                ("Tui fennel", Live { day: 3, done: true }),
                ("Gui garlic", Live { day: 2, done: true }),
                (
                    "Gui hummus",
                    Live {
                        day: 1,
                        done: false
                    }
                ),
                (
                    "Android ice",
                    Live {
                        day: 2,
                        done: false
                    }
                ),
                ("Android jam", Trashed),
            ]
        );
    }
}
