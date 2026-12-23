//! Every `fixtures/viewmodels` file (the core's view models of every
//! screen), drawn by the real view without a core, in both themes: every
//! row the view model shows is painted, rows don't overlap, the panes run
//! sources | plan | detail, and each dialog and overlay has its controls.
//! The headless screenshots (`nix run .#desktop-goldens`) compare the same
//! renders' pixels.

mod support;

use gpui::TestAppContext;
use iwilldo_core::{
    event::{Flow, ItemRef, ListRef, PlanMode, SplitDirection},
    view_model::{DialogVm, EditKind, OverlayVm, Phase, RowKind, RowVm, ViewModel},
};
use iwilldo_desktop::{Layout, Pane};
use support::fixture::{self, FixtureView};

fn check_rows(name: &str, layout: &Layout, pane: Pane, rows: &[RowVm]) {
    for row in rows {
        let painted = layout
            .lists
            .iter()
            .filter(|l| l.pane == pane)
            .flat_map(|l| &l.rows)
            .find(|r| r.row == row.row)
            .unwrap_or_else(|| {
                panic!(
                    "{name}: {:?} ({}) isn't painted in {pane:?}:\n{}",
                    row.row,
                    row.title,
                    layout.describe()
                )
            });
        assert!(
            f32::from(painted.bounds.size.height) > 0.,
            "{name}: {} has no size",
            row.title
        );
    }
}

/// The overdue group, and every day once: in place, with every row it has
/// (a month's cell counts the ones it has no room for).
fn check_plan(name: &str, vm: &ViewModel, layout: &Layout) {
    let lists: Vec<_> = layout
        .lists
        .iter()
        .filter(|l| l.pane == Pane::Plan && l.list != ListRef::Overdue)
        .collect();
    assert_eq!(lists.len(), vm.plan.days.len(), "{name}: the plan's days");
    assert_eq!(
        layout.list(Pane::Plan, &ListRef::Overdue).is_some(),
        vm.plan.overdue.is_some(),
        "{name}: the overdue group"
    );
    if let Some(overdue) = &vm.plan.overdue {
        check_rows(name, layout, Pane::Plan, &overdue.rows);
    }
    for (day, list) in vm.plan.days.iter().zip(&lists) {
        assert_eq!(day.list.list, list.list, "{name}: the days in order");
        if vm.plan.mode == PlanMode::Month {
            let tasks = day
                .list
                .rows
                .iter()
                .chain(&day.list.done)
                .chain(&day.upcoming)
                .filter(|r| r.kind != RowKind::Placeholder)
                .count();
            let painted = list
                .rows
                .iter()
                .filter(|r| !matches!(r.row.item, ItemRef::Placeholder))
                .count();
            assert_eq!(painted + list.hidden, tasks, "{name}: {}", day.label);
            assert_eq!(
                layout.button(&format!("more:day:{}", day.date)).is_some(),
                list.hidden > 0,
                "{name}: {}",
                day.label
            );
        } else {
            // A placeholder with nothing to say takes no line of its own
            // unless it has the focus.
            let (silent, rows): (Vec<_>, Vec<_>) =
                day.list.rows.iter().cloned().partition(|r| {
                    r.kind == RowKind::Placeholder && r.title.is_empty() && !r.focused
                });
            check_rows(name, layout, Pane::Plan, &rows);
            for row in silent {
                let painted = list.rows.iter().any(|r| r.row == row.row);
                assert!(!painted, "{name}: a blank line in {}", day.label);
            }
            check_rows(name, layout, Pane::Plan, &day.list.done);
            check_rows(name, layout, Pane::Plan, &day.upcoming);
        }
    }
    // Weeks run down (Monday on top, a week a column) or across (a week a
    // row), as a month always does.
    let place = |i: usize| lists[i].bounds;
    match vm.plan.mode {
        PlanMode::Today => {
            if let Some(overdue) = layout.list(Pane::Plan, &ListRef::Overdue) {
                let (overdue, today) = (overdue.bounds, place(0));
                match vm.layout.plan_flow {
                    Flow::Down => assert!(overdue.bottom() <= today.top(), "{name}: above"),
                    Flow::Across => assert!(overdue.right() <= today.left(), "{name}: beside"),
                }
            }
        }
        PlanMode::Week | PlanMode::TwoWeeks if vm.layout.plan_flow == Flow::Down => {
            for i in 1..lists.len() {
                if i % 7 == 0 {
                    assert_eq!(place(i).top(), place(0).top(), "{name}: the next Monday");
                    assert!(place(i).left() >= place(0).right(), "{name}: beside");
                } else {
                    assert_eq!(place(i).left(), place(i - 1).left(), "{name}: one column");
                    assert!(place(i).top() >= place(i - 1).bottom(), "{name}: downwards");
                }
            }
        }
        PlanMode::Week | PlanMode::TwoWeeks | PlanMode::Month => {
            for i in 1..lists.len() {
                if i % 7 == 0 {
                    assert!(
                        place(i).top() >= place(i - 7).bottom(),
                        "{name}: a new week"
                    );
                } else {
                    assert_eq!(place(i).top(), place(i - 1).top(), "{name}: one week");
                    assert!(place(i).left() >= place(i - 1).right(), "{name}: across");
                }
            }
        }
    }
}

fn check(name: &str, vm: &ViewModel, layout: &Layout, scrolls: &dyn Fn(&str) -> f32) {
    // Rows of one list never overlap.
    for list in &layout.lists {
        for pair in list.rows.windows(2) {
            assert!(
                pair[0].bounds.bottom() <= pair[1].bounds.top() + gpui::px(0.5),
                "{name}: {} overlaps {}",
                pair[0].title,
                pair[1].title
            );
        }
    }
    let renaming = vm.editing.as_ref().is_some_and(|e| {
        matches!(
            e.kind,
            EditKind::Title | EditKind::ChecklistItem | EditKind::TreeTitle
        )
    });
    assert_eq!(
        layout.button("quick-add").is_some(),
        // (The line of an editor or the search takes its place.)
        vm.phase == Phase::Ready
            && vm.space.is_some()
            && layout.button("line:icon").is_none()
            && !renaming,
        "{name}: something to add to"
    );
    if vm.phase == Phase::Welcome {
        assert!(layout.button("sign-in").is_some(), "{name}: sign in");
        return;
    }
    if vm.phase != Phase::Ready || vm.space.is_none() {
        return;
    }
    match &vm.overlay {
        None => {
            let shows_sources = vm.layout.sources_visible && !vm.layout.zen;
            if shows_sources {
                for entry in &vm.sources.entries {
                    assert!(
                        layout.row(Pane::Sources, &entry.title).is_some(),
                        "{name}: entry {}",
                        entry.title
                    );
                }
                for list in vm.sources.lists.iter().chain(&vm.sources.stash) {
                    check_rows(name, layout, Pane::Sources, &list.rows);
                    if !list.done_folded {
                        check_rows(name, layout, Pane::Sources, &list.done);
                    }
                }
            }
            check_plan(name, vm, layout);
            let days: Vec<_> = layout
                .lists
                .iter()
                .filter(|l| l.pane == Pane::Plan)
                .collect();
            if shows_sources && let Some(first) = days.first() {
                for left in layout.lists.iter().filter(|l| l.pane == Pane::Sources) {
                    // Columns that don't fit scroll in the lists' area.
                    let right = if left.scrolls.iter().any(|s| s == "sources-lists") {
                        scrolls("sources-lists")
                    } else {
                        f32::from(left.bounds.right())
                    };
                    let (left, plan) = (&left.bounds, &first.bounds);
                    let apart = match vm.layout.split {
                        SplitDirection::SideBySide => right <= f32::from(plan.left()) + 0.5,
                        SplitDirection::Stacked => left.top() < plan.top(),
                    };
                    assert!(apart, "{name}: the left side | the plan");
                }
                assert!(layout.button("divider").is_some(), "{name}: the divider");
            }
            if let Some(detail) = vm
                .detail
                .as_ref()
                .filter(|_| vm.layout.detail_visible && !vm.layout.zen)
            {
                check_rows(name, layout, Pane::Detail, &detail.checklist.rows);
                let checklist = layout
                    .list(Pane::Detail, &detail.checklist.list)
                    .expect("the checklist");
                for day in &days {
                    assert!(
                        day.bounds.right() <= checklist.bounds.left(),
                        "{name}: plan | detail"
                    );
                }
            }
        }
        Some(OverlayVm::Search { results, .. }) => {
            check_rows(name, layout, Pane::Overlay, results);
        }
        Some(OverlayVm::Trash { rows, .. }) => {
            for row in rows {
                assert!(
                    layout.row(Pane::Overlay, &row.title).is_some(),
                    "{name}: {}",
                    row.title
                );
                assert!(
                    layout
                        .button(&format!("trash:restore:{}", row.title))
                        .is_some(),
                    "{name}: restore {}",
                    row.title
                );
            }
        }
        Some(OverlayVm::Settings(settings)) => {
            assert!(layout.button("settings:close").is_some(), "{name}");
            assert!(layout.button("settings:theme:system").is_some(), "{name}");
            let named = |start: &str, end: &str| {
                let buttons = layout.buttons.iter();
                buttons
                    .filter(|b| b.name.starts_with(start) && b.name.ends_with(end))
                    .count()
            };
            assert_eq!(
                named("settings:share:", ":less"),
                settings.arrangements.len(),
                "{name}"
            );
            assert_eq!(
                named("settings:palette:", ""),
                settings.palettes.len(),
                "{name}"
            );
            if let Some(space) = &settings.space
                && space.is_owner
            {
                assert!(layout.input("settings:invite").is_some(), "{name}");
            }
        }
        Some(OverlayVm::Help { .. }) => {}
    }
    match &vm.dialog {
        Some(DialogVm::Choose {
            choices, filter, ..
        }) => {
            for choice in choices {
                assert!(
                    layout.button(&format!("choice:{}", choice.label)).is_some(),
                    "{name}: choice {}",
                    choice.label
                );
            }
            assert_eq!(layout.input("filter").is_some(), filter.is_some(), "{name}");
        }
        Some(DialogVm::Date { quick, .. }) => {
            for q in quick {
                assert!(
                    layout.button(&format!("date:{}", q.label)).is_some(),
                    "{name}"
                );
            }
            assert!(layout.button("date:clear").is_some(), "{name}");
            assert!(layout.input("date").is_some(), "{name}");
        }
        Some(DialogVm::Rule { .. }) => {
            for freq in ["daily", "weekly", "monthly", "yearly"] {
                assert!(
                    layout.button(&format!("rule:freq:{freq}")).is_some(),
                    "{name}"
                );
            }
            assert!(layout.button("dialog:ok").is_some(), "{name}");
        }
        Some(DialogVm::Project { colors, .. }) => {
            for color in colors {
                assert!(
                    layout.button(&format!("project:color:{color}")).is_some(),
                    "{name}"
                );
            }
            assert!(layout.input("title").is_some(), "{name}");
        }
        Some(DialogVm::Confirm { .. }) => {
            assert!(layout.button("dialog:ok").is_some(), "{name}");
            assert!(layout.button("dialog:cancel").is_some(), "{name}");
        }
        Some(DialogVm::Capture { .. }) | None => {}
    }
    if vm
        .editing
        .as_ref()
        .is_some_and(|e| e.kind == iwilldo_core::view_model::EditKind::Description)
    {
        assert!(layout.input("description").is_some(), "{name}: the editor");
    }
}

/// The review's D13: the screenshot set holds drags in flight
/// (`DRAG_SCENES`). Each one's rows are painted in its fixture, and holding
/// it there shows what the scene is for.
#[gpui::test]
fn the_drag_scenes_hover_what_they_show(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton, point};
    use iwilldo_core::event::{DropAt, Edge};
    let mut f = FixtureView::open(cx, fixture::load("app__loaded"));
    // The size the screenshots are taken at: what is out of sight there
    // can't be grabbed.
    f.cx.simulate_resize(gpui::size(gpui::px(1280.), gpui::px(800.)));
    f.settle();
    for (scene, name, spec) in iwilldo_desktop::DRAG_SCENES {
        let spec = iwilldo_desktop::DragSpec::parse(spec).expect("a drag");
        f.show(fixture::load(name));
        let layout = f.layout();
        let (from, to) = spec
            .points(&layout)
            .unwrap_or_else(|| panic!("{scene}: its rows aren't painted:\n{}", layout.describe()));
        f.cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        for step in 1..=8 {
            let t = step as f32 / 8.;
            let p = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
            f.cx.simulate_mouse_move(p, MouseButton::Left, Modifiers::none());
        }
        f.settle();
        let hint = f.view.read_with(&f.cx, |v, _| v.drop_hint().cloned());
        let target = layout.row(spec.to.0, &spec.to.1).map(|r| r.row.clone());
        match *scene {
            "drag-day" => assert_eq!(
                hint,
                target.map(|row| DropAt::Row {
                    row,
                    edge: Edge::Bottom
                }),
                "{scene}"
            ),
            // The pointer is on none of the day's rows: the day itself
            // takes the task, at its end.
            "drag-day-empty" | "drag-month" => assert_eq!(
                hint,
                target.map(|row| DropAt::List {
                    list: row.list,
                    edge: Edge::Bottom
                }),
                "{scene}"
            ),
            "drag-entry" => assert!(
                matches!(&hint, Some(DropAt::Row { row, .. }) if Some(row) == target.as_ref()),
                "{scene}: {hint:?}"
            ),
            "drag-tree" => assert_eq!(
                hint,
                target.map(|row| DropAt::Row {
                    row,
                    edge: Edge::Top
                }),
                "{scene}"
            ),
            "drag-header" => assert!(
                matches!(
                    &hint,
                    Some(DropAt::List {
                        list: ListRef::Section { .. },
                        edge: Edge::Top
                    })
                ),
                "{scene}: {hint:?}"
            ),
            "drag-refused" => assert_eq!(hint, None, "{scene}: a header that takes no drops"),
            other => panic!("a scene this test doesn't know: {other}"),
        }
        f.cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        f.settle();
        f.events();
    }
}

#[gpui::test]
fn every_fixture_renders_in_both_themes(cx: &mut TestAppContext) {
    let fixtures = fixture::all();
    assert!(fixtures.len() >= 50, "{} fixtures", fixtures.len());
    let mut f = FixtureView::open(cx, fixtures[0].1.clone());
    let mut rendered = 0;
    for (name, vm) in &fixtures {
        if name.starts_with("capture__") {
            continue;
        }
        for dark in [false, true] {
            let mut vm = vm.clone();
            vm.theme.dark = dark;
            f.show(vm.clone());
            let mode = f.cx.update(|_, cx| gpui_component::Theme::global(cx).mode);
            assert_eq!(
                mode.is_dark(),
                dark,
                "{name}: the theme follows ThemeVm.dark"
            );
            let layout = f.layout();
            // Where a scroll container ends on its right.
            let ends = f.view.read_with(&f.cx, |v, _| {
                ["sources-lists", "plan-weeks"]
                    .map(|s| (s, v.scroll_bounds(s).map(|b| f32::from(b.right()))))
            });
            let ends = |name: &str| {
                let end = ends.iter().find(|(s, _)| *s == name);
                end.and_then(|(_, right)| *right).expect("a container")
            };
            check(name, &vm, &layout, &ends);
            rendered += 1;
        }
        // Drawing a view model sends nothing to the core.
        assert!(f.events().is_empty(), "{name}");
    }
    assert!(rendered >= 100, "{rendered}");
}
