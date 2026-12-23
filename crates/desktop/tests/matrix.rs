//! The rows of PLAN §5's matrix the other suites don't reach: recurring
//! templates (edit the rule, convert back to a task); creating projects,
//! folders and sections; the config's layout and theme; another process's
//! write showing up (the shared replica, as the runtime's watcher reports
//! it).

mod support;

use gpui::{TestAppContext, rgb};
use iwilldo_core::{
    Event,
    event::{NavEvent, PlanMode, Source},
    view_model::{DialogVm, EditKind, RowKind},
};
use iwilldo_desktop::{Pane, theme};
use iwilldo_runtime::InlineRuntime;
use support::{seed::date, *};

fn kind_of(h: &Harness, title: &str) -> Option<RowKind> {
    all_rows(&h.vm())
        .into_iter()
        .find(|r| r.title == title)
        .map(|r| r.kind)
}

#[gpui::test]
fn a_template_edits_its_rule_and_converts_back(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.click_row(Pane::Sources, "Home");
    assert_eq!(kind_of(&h, "Take out the trash"), Some(RowKind::Template));
    // The detail shows the rule in words.
    h.click_row(Pane::Sources, "Take out the trash");
    h.keys("v");
    assert_eq!(
        h.vm().detail.and_then(|d| d.recurrence).as_deref(),
        Some("every week on Monday, Thursday")
    );
    // `T` on a template edits its rule.
    h.keys("T");
    let Some(DialogVm::Rule { title, rule, .. }) = h.vm().dialog else {
        panic!("the rule editor: {:?}", h.vm().dialog);
    };
    assert_eq!(title, "Repeat");
    assert_eq!(rule.weekdays, [0, 3]);
    h.click_button("rule:day:thu");
    h.click_button("rule:day:fri");
    h.click_button("dialog:ok");
    assert!(h.vm().dialog.is_none(), "{:?}", h.vm().dialog);
    assert_eq!(
        h.vm().detail.and_then(|d| d.recurrence).as_deref(),
        Some("every week on Monday, Friday")
    );
    // Its upcoming occurrences follow in the plan (Friday 18).
    let friday = h
        .vm()
        .plan
        .days
        .iter()
        .find(|d| d.date == date(2))
        .cloned()
        .unwrap();
    assert!(
        friday
            .upcoming
            .iter()
            .any(|r| r.title == "Take out the trash")
    );
    // The action menu converts it back to a task.
    h.keys("a");
    h.click_button("choice:Convert to task");
    assert_eq!(kind_of(&h, "Take out the trash"), Some(RowKind::Task));
}

/// The review's D3: projects, folders and sections by mouse. "+ New
/// project" under the tree, and a right-click on a tree entry opens its
/// menu (edit, new sub-project, folder, section, move, delete).
#[gpui::test]
fn the_tree_is_managed_by_mouse(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_button("tree:new-project");
    assert_eq!(h.vm().editing.map(|e| e.kind), Some(EditKind::NewProject));
    h.type_text("Garden");
    h.keys("enter");
    let garden = h
        .vm()
        .sources
        .entries
        .iter()
        .find(|e| e.title == "Garden")
        .cloned()
        .expect("created");
    assert_eq!(garden.depth, 0, "a top-level project");
    assert!(h.has_row(Pane::Sources, "Garden"));
    // A right-click on a folder: its menu, without selecting it.
    let selected = h.vm().sources.selected;
    h.right_click_row(Pane::Sources, "Areas");
    let Some(DialogVm::Choose { title, .. }) = h.vm().dialog else {
        panic!("the folder's menu");
    };
    assert_eq!(title, "Areas");
    assert_eq!(h.vm().sources.selected, selected);
    h.click_button("choice:New folder inside");
    assert_eq!(h.vm().editing.map(|e| e.kind), Some(EditKind::NewFolder));
    h.type_text("Errands");
    h.keys("enter");
    let errands = h
        .vm()
        .sources
        .entries
        .iter()
        .find(|e| e.title == "Errands")
        .cloned()
        .expect("created");
    assert!(errands.is_folder);
    assert_eq!(errands.depth, 1, "inside Areas");
    // A project's menu: Edit project… opens the form.
    h.right_click_row(Pane::Sources, "Work");
    h.click_button("choice:Edit project…");
    assert!(matches!(h.vm().dialog, Some(DialogVm::Project { .. })));
}

#[gpui::test]
fn projects_folders_and_sections_are_created_from_the_tree(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    // A sub-project of Website, named in the line.
    h.click_row(Pane::Sources, "Website");
    h.keys("a");
    h.click_button("choice:New sub-project");
    assert_eq!(h.vm().editing.map(|e| e.kind), Some(EditKind::NewProject));
    h.type_text("Blog");
    h.keys("enter");
    let blog = h
        .vm()
        .sources
        .entries
        .iter()
        .find(|e| e.title == "Blog")
        .cloned()
        .expect("created");
    assert_eq!(blog.depth, 2);
    assert!(
        matches!(h.vm().sources.selected, Source::Project { .. }),
        "the new project is selected"
    );
    assert!(h.has_row(Pane::Sources, "Blog"));
    // A folder beside Work.
    h.click_row(Pane::Sources, "Work");
    h.keys("a");
    h.click_button("choice:New folder below");
    h.type_text("Errands");
    h.keys("enter");
    let errands = h
        .vm()
        .sources
        .entries
        .iter()
        .find(|e| e.title == "Errands")
        .cloned()
        .expect("created");
    assert!(errands.is_folder);
    // A section at the end of Home; `o` on a tree row is a project beside it.
    h.click_row(Pane::Sources, "Home");
    h.keys("a");
    h.click_button("choice:New section");
    h.type_text("Garden");
    h.keys("enter");
    assert!(source_list(&h.vm(), "Garden").is_some());
    h.click_row(Pane::Sources, "Home");
    h.keys("o");
    h.type_text("Hobbies");
    h.keys("enter");
    assert!(h.vm().sources.entries.iter().any(|e| e.title == "Hobbies"));
    // Rename with `i` in the line.
    h.click_row(Pane::Sources, "Hobbies");
    h.keys("i");
    assert_eq!(h.line_text(), "Hobbies");
    h.type_text(" & fun");
    h.keys("enter");
    assert!(
        h.vm()
            .sources
            .entries
            .iter()
            .any(|e| e.title == "Hobbies & fun")
    );
}

#[gpui::test]
fn the_config_sets_pane_widths_and_colours(cx: &mut TestAppContext) {
    let loaded = iwilldo_config::parse(
        "[layout]\nsources_width = 40\ndetail_width = 20\n\n[theme]\naccent = \"#ff0000\"\n",
    );
    assert_eq!(loaded.issues, []);
    let mut h = Harness::open(
        cx,
        Open {
            config: loaded.config,
            ..Open::default()
        },
    );
    let width = f32::from(h.cx.update(|window, _| window.viewport_size().width));
    let tree = h
        .list(Pane::Sources, &iwilldo_core::event::ListRef::Tree)
        .bounds;
    let share = (f32::from(tree.size.width) + 8.) / width;
    assert!((0.38..0.42).contains(&share), "sources {share}");
    // The accent is gpui-component's primary (focus, selection, links).
    let primary =
        h.cx.update(|_, cx| gpui_component::Theme::global(cx).primary);
    assert_eq!(primary, rgb(0xff0000).into());
    // The detail pane takes its configured share.
    h.click_button("plan-mode:week");
    h.click_row(Pane::Plan, "Vacuum");
    h.keys("v");
    let checklist = h
        .list(
            Pane::Detail,
            &iwilldo_core::event::ListRef::Checklist {
                parent: h.week.vacuum.to_string(),
            },
        )
        .bounds;
    let share = (f32::from(checklist.size.width) + 16.) / width;
    assert!((0.18..0.22).contains(&share), "detail {share}");
}

/// `[theme]` `font` and `font_size`: what everything is drawn in, and how
/// much room it takes.
#[gpui::test]
fn the_config_sets_the_font_and_its_size(cx: &mut TestAppContext) {
    // Painted: a long title in a narrow day, and the header above it.
    let painted = |theme: &str, cx: &mut TestAppContext| {
        let loaded = iwilldo_config::parse(&format!("[theme]\n{theme}"));
        assert_eq!(loaded.issues, []);
        let mut h = Harness::open(
            cx,
            Open {
                config: loaded.config,
                ..Open::default()
            },
        );
        h.core.core.borrow_mut().send(Event::Capture {
            text: format!("{} @today", "Sand the window frames ".repeat(3).trim()),
        });
        h.settle();
        let title = "Sand the window frames ".repeat(3);
        let (_, row) = h.row(Pane::Plan, title.trim());
        let (font, mono, size) = h.cx.update(|_, cx| {
            let theme = gpui_component::Theme::global(cx);
            (
                theme.font_family.to_string(),
                theme.mono_font_family.to_string(),
                f32::from(theme.font_size),
            )
        });
        assert_eq!(font, mono, "one face everywhere");
        (font, size, f32::from(row.size.height))
    };
    // The test platform has no Consolas: the bundled face.
    let (font, size, height) = painted("", cx);
    assert_eq!((font.as_str(), size), (theme::BUNDLED_FONT, 14.));
    let (font, size, same) = painted("font = \"Cascadia Mono\"\n", cx);
    assert_eq!((font.as_str(), size), ("Cascadia Mono", 14.));
    assert_eq!(same, height);
    let (font, size, bigger) = painted("font_size = 20\n", cx);
    assert_eq!((font.as_str(), size), (theme::BUNDLED_FONT, 20.));
    // What holds the text grows with it: nothing is cut off.
    assert!(bigger >= height * 1.3, "{bigger} at 20, {height} at 14");
}

#[gpui::test]
fn the_focused_row_scrolls_into_view(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    for n in 0..40 {
        h.core.core.borrow_mut().send(Event::Capture {
            text: format!("Errand {n:02} @today"),
        });
    }
    h.settle();
    // j walks down today's column (the plumber, the slides, the errands);
    // the column follows the focus.
    for _ in 0..41 {
        h.cx.simulate_keystrokes("j");
    }
    h.settle();
    h.settle();
    let focus = focused(&h.vm()).expect("a focused row");
    assert_eq!(focus, "Errand 38");
    let view = h
        .view
        .read_with(&h.cx, |v, _| v.scroll_bounds("plan"))
        .expect("the plan scrolls");
    let (_, row) = h.row(Pane::Plan, &focus);
    assert!(
        view.top() <= row.top() && row.bottom() <= view.bottom(),
        "{row:?} not inside {view:?}"
    );
    // And back up.
    for _ in 0..40 {
        h.cx.simulate_keystrokes("k");
    }
    h.settle();
    h.settle();
    assert_eq!(focused(&h.vm()).as_deref(), Some("Call the plumber"));
    let (_, first) = h.row(Pane::Plan, "Call the plumber");
    assert!(
        view.top() <= first.top() && first.bottom() <= view.bottom(),
        "{first:?} not inside {view:?}"
    );
}

#[gpui::test]
fn another_process_s_write_shows_up(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    // `iwilldo add` (another process on the same replica) captures a task.
    let mut other = InlineRuntime::open(&options(&h.replica, false), |_| {});
    other.start_core();
    other.send(Event::Nav(NavEvent::SelectSource {
        source: Source::Inbox,
    }));
    other.send(Event::Capture {
        text: "From the TUI @today".into(),
    });
    drop(other);
    assert!(!day(&h.vm(), &date(0)).contains(&"From the TUI".to_owned()));
    // The runtime's watcher reports the foreign commit; the GUI redraws.
    h.core.core.borrow_mut().check_replica();
    h.settle();
    assert!(day(&h.vm(), &date(0)).contains(&"From the TUI".to_owned()));
    assert!(h.has_row(Pane::Plan, "From the TUI"));
}
