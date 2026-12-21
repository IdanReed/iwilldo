//! Hand-built view models for the TUI's tests (stable, unlike the core's
//! fixtures, which follow the core).

use iwilldo_core::{
    ViewModel,
    event::{ItemRef, ListRef, PlanMode, RowRef, Source},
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
    }
}

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// A ready view: Today selected (overdue + today), Inbox, Stash and a Home
/// project; the plan for 14–27 Dec 2026 with today Wed 16.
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
    let mut today_entry = entry(Source::Today, "t", "Today", "2");
    today_entry.overdue = "1".into();
    today_entry.selected = true;
    let mut home = entry(Source::Project { id: "p1".into() }, "p1", "Home", "3");
    home.icon = "🏠".into();
    home.has_children = true;
    home.expanded = true;
    vm.sources.entries = vec![
        today_entry,
        entry(Source::Inbox, "i", "Inbox", "1"),
        entry(Source::Stash, "st", "Stash", ""),
        home,
    ];
    let mut sink = task_row(ListRef::Overdue, "a", "Fix the sink");
    sink.nature = NatureVm::Red;
    sink.day = Some("overdue 2d".into());
    sink.home = Some(ChipVm {
        label: "Home › Week".into(),
        short: "🏠".into(),
        color: Some("green".into()),
    });
    let today = ListRef::Day {
        date: "2026-12-16".into(),
    };
    let mut call = task_row(today.clone(), "b", "Call the plumber");
    call.nature = NatureVm::Green;
    call.checklist = Some("1/3".into());
    let mut milk = task_row(today.clone(), "c", "Buy milk");
    milk.done = true;
    let mut today_list = list(today.clone(), "Today", vec![call.clone()]);
    today_list.done = vec![milk.clone()];
    vm.sources.selected = Source::Today;
    vm.sources.lists = vec![
        list(ListRef::Overdue, "Overdue", vec![sink.clone()]),
        today_list,
    ];

    vm.plan.mode = PlanMode::TwoWeeks;
    vm.plan.title = "14 – 27 Dec 2026".into();
    vm.plan.days = (0..14)
        .map(|i| {
            let n = 14 + i;
            let date = format!("2026-12-{n}");
            let list_ref = ListRef::Day { date: date.clone() };
            let mut rows = Vec::new();
            let mut done = Vec::new();
            if n == 14 {
                let mut s = sink.clone();
                s.row.list = list_ref.clone();
                s.day = None;
                rows.push(s);
            }
            if n == 16 {
                let mut c = call.clone();
                c.focused = true;
                rows.push(c);
                done.push(milk.clone());
            }
            let label = format!("{} {n}", WEEKDAYS[i % 7]);
            let mut day_list = list(list_ref, &label, rows);
            day_list.done = done;
            DayVm {
                date,
                long_label: label.clone(),
                label,
                is_today: n == 16,
                is_past: n < 16,
                list: day_list,
                upcoming: Vec::new(),
            }
        })
        .collect();
    vm.selection.focus = Some(RowRef {
        list: today,
        item: ItemRef::Task { id: "b".into() },
    });
    vm.sync.state = SyncState::Idle;
    vm.sync.label = "Synced just now".into();
    vm
}
