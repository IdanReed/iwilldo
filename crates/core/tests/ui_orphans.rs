//! Rows read-repaired into the inbox (ADR 0002 "Read repair", F1's
//! follow-up for the ui half): the ui treats them as inbox rows everywhere.

mod ui_support;

use iwilldo_core::event::{AppEvent, CommandId::*, EditEvent, Event, NavEvent, Source};
use iwilldo_core::testing::*;
use iwilldo_domain::{Field, SectionField, Write};
use ui_support::*;

/// A task whose section another device deleted (concurrently, so it wasn't
/// trashed) shows in the inbox: no chip in the inbox, an "Inbox" chip
/// elsewhere, new rows next to it in the inbox, a search hit going there.
#[test]
fn an_orphaned_task_is_an_inbox_row_everywhere() {
    let (mut shell, w) = local();
    let paint = shell
        .space()
        .tasks
        .values()
        .find(|t| t.title == "Paint the fence")
        .map(|t| t.id)
        .unwrap();
    // Another device deleted the section "Month" holding it.
    let space = shell.space_id();
    let tombstone = stamp(
        vec![Write {
            id: w.home_month,
            field: Field::Section(SectionField::Deleted(true)),
        }],
        shell.now_ms + 60_000,
    );
    for change in &tombstone {
        shell.store.local_seq += 1;
        let seq = shell.store.local_seq;
        shell.store.feed.push((seq, space, change.clone()));
        shell.store.spaces.get_mut(&space).unwrap().1.apply(change);
    }
    shell.send(Event::App(AppEvent::ReplicaChanged));
    assert!(!shell.space().sections.contains_key(&w.home_month));
    assert_eq!(
        shell.space().tasks[&paint].home.section,
        w.home_month,
        "the register is unchanged"
    );

    shell.source(Source::Inbox);
    let vm = shell.vm();
    let row = vm
        .sources
        .lists
        .iter()
        .flat_map(|l| &l.rows)
        .find(|r| r.title == "Paint the fence")
        .expect("shown in the inbox")
        .clone();
    assert_eq!(row.row, section_row(w.inbox, paint));
    assert_eq!(row.home, None, "no chip in its own list");

    // Scheduled today: the plan's row names the inbox.
    shell.click(row.row.clone());
    shell.command(ScheduleToday);
    let vm = shell.vm();
    let day_row = vm
        .plan
        .days
        .iter()
        .flat_map(|d| &d.list.rows)
        .find(|r| r.title == "Paint the fence")
        .expect("on today's plan");
    assert_eq!(
        day_row.home.as_ref().map(|c| c.label.as_str()),
        Some("Inbox")
    );

    // `o` on it in the inbox adds next to it there.
    shell.click(section_row(w.inbox, paint));
    shell.command(NewBelow);
    let editing = shell.vm().editing.expect("the new-task editor");
    assert_eq!(editing.row.list, section_list(w.inbox));
    shell.send(Event::Edit(EditEvent::Cancel));

    // A search hit goes to it in the inbox.
    shell.command(Search);
    shell.nav(NavEvent::SearchQuery {
        query: "fence".into(),
    });
    shell.command(Open);
    let vm = shell.vm();
    assert_eq!(vm.sources.selected, Source::Inbox);
    let focus = vm.selection.focus.expect("focused");
    assert_eq!(focus, section_row(w.inbox, paint));
}
