//! Hand-built view models for the TUI's tests (stable, unlike the core's
//! fixtures, which follow the core).

use iwilldo_core::{
    ViewModel,
    event::{Flow, ItemRef, ListRef, PlanMode, RowRef, Source, SplitDirection},
    view_model::{
        ChipVm, DayVm, ListVm, NatureVm, Phase, RowKind, RowVm, SourceEntryVm, SpaceVm, SyncState,
    },
};

use crate::app::loading;

pub fn task_row(list: ListRef, id: &str, title: &str) -> RowVm {
    RowVm {
        row: RowRef {
            list,
            item: ItemRef::Task { id: id.into() },
        },
        title: title.into(),
        kind: RowKind::Task,
        done: false,
        nature: NatureVm::Unknown,
        assignee: None,
        home: None,
        day: None,
        stashed: false,
        recurring: false,
        has_description: false,
        checklist: None,
        focused: false,
        selected: false,
        cut: false,
        draggable: true,
    }
}

pub fn placeholder(list: ListRef) -> RowVm {
    RowVm {
        row: RowRef {
            list,
            item: ItemRef::Placeholder,
        },
        title: String::new(),
        kind: RowKind::Placeholder,
        draggable: false,
        ..task_row(ListRef::Stash, "", "")
    }
}

pub fn list(list: ListRef, title: &str, rows: Vec<RowVm>) -> ListVm {
    let rows = if rows.is_empty() {
        vec![placeholder(list.clone())]
    } else {
        rows
    };
    ListVm {
        subtitle: format!(
            "{} left",
            rows.iter().filter(|r| r.kind == RowKind::Task).count()
        ),
        list,
        title: title.into(),
        rows,
        done: Vec::new(),
        done_folded: false,
        accepts_drops: true,
        target: false,
    }
}

fn entry(source: Source, id: &str, title: &str, count: &str) -> SourceEntryVm {
    SourceEntryVm {
        row: RowRef {
            list: ListRef::Tree,
            item: ItemRef::Project { id: id.into() },
        },
        source: Some(source),
        title: title.into(),
        icon: String::new(),
        color: None,
        depth: 0,
        is_folder: false,
        expanded: false,
        has_children: false,
        count: count.into(),
        overdue: String::new(),
        selected: false,
        focused: false,
        draggable: true,
        target: false,
    }
}

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// The first (month, day) shown in each mode around today, Mon 21 Dec 2026,
/// and how many days.
fn period(mode: PlanMode) -> ((u8, u8), usize, &'static str) {
    match mode {
        PlanMode::Today => ((12, 21), 1, "Today, Mon 21 Dec"),
        PlanMode::Week => ((12, 21), 7, "21 – 27 Dec 2026"),
        PlanMode::TwoWeeks => ((12, 21), 14, "21 Dec 2026 – 3 Jan 2027"),
        PlanMode::Month => ((11, 30), 35, "December 2026"),
    }
}

/// The days of `mode`'s period, with some tasks around today; "Call the
/// plumber" (today) is focused.
fn days(mode: PlanMode) -> Vec<DayVm> {
    let ((mut month, mut day), count, _) = period(mode);
    (0..count)
        .map(|i| {
            let year = if month == 1 { 2027 } else { 2026 };
            let date = format!("{year}-{month:02}-{day:02}");
            let list_ref = ListRef::Day { date: date.clone() };
            let task = |id: &str, title: &str| task_row(list_ref.clone(), id, title);
            let mut rows = Vec::new();
            let mut done = Vec::new();
            let mut upcoming = Vec::new();
            match (month, day) {
                (12, 18) => rows.push(task("sink", "Fix the sink")),
                (12, 21) => {
                    let mut call = task("call", "Call the plumber");
                    call.nature = NatureVm::Green;
                    call.checklist = Some("1/3".into());
                    call.focused = true;
                    rows.push(call);
                    rows.push(task("tax", "Collect the receipts for the tax return"));
                    let mut milk = task("milk", "Buy milk");
                    milk.done = true;
                    done.push(milk);
                }
                (12, 23) => {
                    for (i, title) in [
                        "Wrap the presents",
                        "Order the groceries for Christmas dinner",
                        "Pick up Noa at the airport",
                        "Clean the oven",
                    ]
                    .iter()
                    .enumerate()
                    {
                        rows.push(task(&format!("w{i}"), title));
                    }
                }
                (12, 29) => rows.push(task("dentist", "Dentist")),
                _ => {}
            }
            if (month, day) == (12, 25) {
                let mut plants = task("plants", "Water the plants");
                plants.kind = RowKind::Upcoming;
                plants.recurring = true;
                upcoming.push(plants);
            }
            let label = format!("{} {day}", WEEKDAYS[i % 7]);
            let mut list = list(list_ref, &label, rows);
            list.done = done;
            let out = DayVm {
                date,
                long_label: label.clone(),
                label,
                is_today: (month, day) == (12, 21),
                is_past: month == 11 || month == 12 && day < 21,
                in_period: mode != PlanMode::Month || month == 12,
                list,
                upcoming,
            };
            let last = if month == 11 { 30 } else { 31 };
            (month, day) = if day == last {
                (month % 12 + 1, 1)
            } else {
                (month, day + 1)
            };
            out
        })
        .collect()
}

/// Shows the plan in `mode`, at the core's default share for it.
pub fn set_mode(vm: &mut ViewModel, mode: PlanMode) {
    let sink = {
        let mut sink = task_row(ListRef::Overdue, "sink", "Fix the sink");
        sink.nature = NatureVm::Red;
        sink.day = Some("overdue 3d".into());
        sink.home = Some(ChipVm {
            label: "Home › Week".into(),
            short: "🏠".into(),
            color: Some("green".into()),
        });
        sink
    };
    vm.plan.mode = mode;
    vm.plan.title = period(mode).2.into();
    vm.plan.days = days(mode);
    vm.plan.overdue_label = "1 overdue".into();
    vm.plan.overdue =
        (mode == PlanMode::Today).then(|| list(ListRef::Overdue, "Overdue", vec![sink]));
    vm.layout.plan_share = match (vm.layout.split, mode) {
        (SplitDirection::SideBySide, PlanMode::Today) => 30,
        (SplitDirection::SideBySide, PlanMode::Week) => 40,
        (SplitDirection::SideBySide, PlanMode::TwoWeeks) => 55,
        (SplitDirection::SideBySide, PlanMode::Month) => 65,
        (SplitDirection::Stacked, PlanMode::Today) => 40,
        (SplitDirection::Stacked, PlanMode::Month) => 60,
        (SplitDirection::Stacked, _) => 55,
    };
}

/// Splits the window in `direction`, with the default share and flows.
pub fn set_split(vm: &mut ViewModel, direction: SplitDirection) {
    vm.layout.split = direction;
    vm.layout.sources_flow = Flow::Across;
    vm.layout.plan_flow = match direction {
        SplitDirection::SideBySide => Flow::Down,
        SplitDirection::Stacked => Flow::Across,
    };
    set_mode(vm, vm.plan.mode);
}

/// Opens the stash beside the selected source.
pub fn open_stash(vm: &mut ViewModel) {
    let rows = ["Learn to solder", "Sort the photos of the summer trip"]
        .iter()
        .enumerate()
        .map(|(i, title)| task_row(ListRef::Stash, &format!("st{i}"), title))
        .collect();
    vm.sources.stash = Some(list(ListRef::Stash, "Stash", rows));
}

/// A ready view: the Home project selected (three sections), the plan on
/// the week of Mon 21 Dec 2026 (today).
pub fn ready() -> ViewModel {
    let mut vm = loading();
    vm.phase = Phase::Ready;
    vm.space = Some(SpaceVm {
        id: "s1".into(),
        name: "Personal".into(),
        shared: false,
        yours_only: false,
        others: Vec::new(),
    });
    let mut home = entry(Source::Project { id: "p1".into() }, "p1", "Home", "6");
    home.icon = "🏠".into();
    home.selected = true;
    let mut garden = entry(Source::Project { id: "p2".into() }, "p2", "Garden", "12");
    garden.icon = "🌱".into();
    garden.overdue = "1".into();
    vm.sources.entries = vec![
        entry(Source::Inbox, "i", "Inbox", "1"),
        entry(Source::Stash, "st", "Stash", "2"),
        home,
        garden,
    ];
    vm.sources.selected = Source::Project { id: "p1".into() };
    let section = |id: &str, title: &str, titles: &[&str]| {
        let list_ref = ListRef::Section { id: id.into() };
        let rows = titles
            .iter()
            .enumerate()
            .map(|(i, t)| task_row(list_ref.clone(), &format!("{id}{i}"), t))
            .collect();
        list(list_ref, title, rows)
    };
    let mut week = section(
        "week",
        "Week",
        &[
            "Fix the sink",
            "Call the plumber",
            "Paint the hallway before the guests arrive",
        ],
    );
    week.rows[0].nature = NatureVm::Red;
    week.rows[0].day = Some("overdue 3d".into());
    week.rows[1].nature = NatureVm::Green;
    week.rows[1].checklist = Some("1/3".into());
    week.rows[1].day = Some("Today".into());
    vm.sources.lists = vec![
        week,
        section("month", "Month", &["Replace the smoke alarm batteries"]),
        section("ideas", "Ideas", &["Bookshelf for the study", "Heat pump"]),
    ];
    set_mode(&mut vm, PlanMode::Week);
    vm.selection.focus = Some(RowRef {
        list: ListRef::Day {
            date: "2026-12-21".into(),
        },
        item: ItemRef::Task { id: "call".into() },
    });
    vm.sync.state = SyncState::Idle;
    vm.sync.label = "Synced just now".into();
    vm
}
