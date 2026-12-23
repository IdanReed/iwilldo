//! Navigation events: sources, plan mode and period, the split, overlays, the detail
//! pane, system back, mobile select mode and tabs.

use crate::Cmd;
use crate::event::NavEvent;

use super::capture;
use super::commands::{change_plan_mode, close_overlay, open_overlay, select_source, set_focus};
use super::edit;
use super::host::Host;
use super::period;
use super::placing;
use super::screen;
use super::state::{
    Focus, Overlay, Pane, keys, prefs, set_flag, set_mobile_tab, set_pane_size, set_plan_share,
    set_split,
};

/// Search results shown (one more is fetched to know there are more).
pub(crate) const SEARCH_LIMIT: usize = 100;

pub(crate) fn open_search(h: &mut dyn Host) {
    open_overlay(
        h,
        Overlay::Search {
            query: String::new(),
            results: Vec::new(),
            more: false,
        },
    );
}

pub(crate) fn handle(h: &mut dyn Host, event: NavEvent) -> Cmd {
    let event = match h.ui().placing {
        Some(_) if h.data_confirm().is_none() => match placing::nav(h, event) {
            Ok(cmd) => return cmd,
            Err(event) => event,
        },
        _ => event,
    };
    match event {
        NavEvent::SelectSource { source } => {
            let source = match h.space() {
                Some(space) => screen::resolve_source(space, &source),
                None => source,
            };
            select_source(h, source);
        }
        NavEvent::SetPlanMode { mode } => change_plan_mode(h, mode),
        NavEvent::SetSplit { split } => set_split(h, split),
        NavEvent::SetPlanShare { percent } => set_plan_share(h, Some(percent)),
        NavEvent::ShowWeek { date } => {
            if let Ok(date) = date.parse::<iwilldo_domain::LocalDate>() {
                let period = period::holding(prefs(h).plan_mode, date, h.today());
                h.ui_mut().period = period;
            }
        }
        NavEvent::OpenSearch => open_search(h),
        NavEvent::SearchQuery { query } => search(h, query),
        NavEvent::OpenTrash => open_overlay(h, Overlay::Trash),
        NavEvent::OpenSettings => {
            open_overlay(h, Overlay::Settings);
            return h.refresh_settings();
        }
        NavEvent::OpenDetail { row } => {
            let screen = screen::build(h);
            let pane = screen.find(&row).map_or(Pane::Plan, |p| screen.pane(p));
            set_focus(
                h,
                Some(Focus {
                    row: row.clone(),
                    pane,
                }),
            );
            edit::show_detail(h, row);
        }
        NavEvent::Back => return back(h),
        NavEvent::SelectMode { on } => {
            let ui = h.ui_mut();
            ui.select_mode = on;
            if !on {
                ui.selection.clear();
            }
        }
        NavEvent::SetMobileTab { tab } => set_mobile_tab(h, tab),
        NavEvent::SetPaneSize { pane, permille } => set_pane_size(h, pane, permille),
        // Nothing is being placed.
        NavEvent::PlaceIn { .. } => {}
    }
    Cmd::done()
}

fn search(h: &mut dyn Host, query: String) {
    if !matches!(h.ui().overlay, Some(Overlay::Search { .. })) {
        open_search(h);
    }
    let mut results = h.search(&query, SEARCH_LIMIT + 1);
    let more = results.len() > SEARCH_LIMIT;
    results.truncate(SEARCH_LIMIT);
    let first = results.first().copied();
    h.ui_mut().overlay = Some(Overlay::Search {
        query,
        results,
        more,
    });
    let ui = h.ui_mut();
    ui.selection.clear();
    ui.focus = first.map(|id| Focus {
        row: super::rows::row_ref(super::rows::ListKey::Search, super::rows::Item::Task(id)),
        pane: Pane::Overlay,
    });
}

/// System back: the capture sheet's date picker → the editor → the dialog → select mode → the overlay → the
/// detail pane. (While placing, `placing::nav` goes back to the name.)
fn back(h: &mut dyn Host) -> Cmd {
    if h.data_confirm().is_some() {
        return h.answer_confirm(false);
    }
    if capture::close_picker(h) {
        return Cmd::done();
    }
    if h.ui().editing.is_some() {
        return edit::cancel(h);
    }
    if h.ui().dialog.is_some() {
        return super::dialogs::handle(h, crate::event::DialogEvent::Cancel);
    }
    let ui = h.ui_mut();
    if ui.select_mode || !ui.selection.is_empty() {
        ui.select_mode = false;
        ui.selection.clear();
        return Cmd::done();
    }
    if ui.overlay.is_some() {
        close_overlay(h);
        return Cmd::done();
    }
    if prefs(h).detail_pane {
        set_flag(h, keys::DETAIL_PANE, false);
    }
    Cmd::done()
}
