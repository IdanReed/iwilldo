//! Every `fixtures/viewmodels` file (the core's view models of every
//! screen), drawn by the real view without a core, in both themes: every
//! row the view model shows is painted, rows don't overlap, the panes run
//! sources | plan | detail, and each dialog and overlay has its controls.
//! The headless screenshots (`nix run .#desktop-goldens`) compare the same
//! renders' pixels.

mod support;

use gpui::TestAppContext;
use iwilldo_core::view_model::{DialogVm, OverlayVm, Phase, RowVm, ViewModel};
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

fn check(name: &str, vm: &ViewModel, layout: &Layout) {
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
                for list in &vm.sources.lists {
                    check_rows(name, layout, Pane::Sources, &list.rows);
                    if !list.done_folded {
                        check_rows(name, layout, Pane::Sources, &list.done);
                    }
                }
            }
            for day in &vm.plan.days {
                check_rows(name, layout, Pane::Plan, &day.list.rows);
                check_rows(name, layout, Pane::Plan, &day.upcoming);
            }
            let days: Vec<_> = layout
                .lists
                .iter()
                .filter(|l| l.pane == Pane::Plan)
                .collect();
            assert_eq!(days.len(), vm.plan.days.len(), "{name}: day columns");
            if shows_sources && let Some(first) = days.first() {
                let tree = layout
                    .list(Pane::Sources, &iwilldo_core::event::ListRef::Tree)
                    .expect("the tree");
                assert!(
                    tree.bounds.right() <= first.bounds.left(),
                    "{name}: sources | plan"
                );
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
    use iwilldo_core::event::{DropAt, Edge, ListRef};
    let mut f = FixtureView::open(cx, fixture::load("app__loaded"));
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
            check(name, &vm, &layout);
            rendered += 1;
        }
        // Drawing a view model sends nothing to the core.
        assert!(f.events().is_empty(), "{name}");
    }
    assert!(rendered >= 100, "{rendered}");
}
