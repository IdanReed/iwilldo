//! The capture sheet (docs/layout.md §Quick add): quick add where there are
//! no panes to place a task in. The typed name fills "when" and "where" with
//! what its syntax says; a choice made by hand wins over it until the sheet
//! closes. What the sheet shows as chosen is what the task gets
//! ([`resolve`]).

use iwilldo_domain::capture::{Capture, parse_capture};
use iwilldo_domain::ids::inbox_section_id;
use iwilldo_domain::ops::{self, NewTask, Position};
use iwilldo_domain::query::{self, TreeKind};
use iwilldo_domain::{Id, LocalDate, SpaceData};

use crate::Cmd;
use crate::data::strings;
use crate::event::{CapturePart, CaptureWhen, DialogEvent, MobileTab, Source};
use crate::view_model::{CapturePickerVm, CapturePlaceVm, CaptureSheetVm, CaptureWhenVm};

use super::dialogs;
use super::edit;
use super::format;
use super::host::Host;
use super::placing;
use super::screen;
use super::state::{Dialog, keys, prefs};
use super::view::quick_dates;

/// Recent places shown.
const RECENT: usize = 5;
/// Places remembered: more than are shown, for those of other spaces.
const REMEMBERED: usize = 20;

/// What was chosen by hand.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Picks {
    pub when: Option<When>,
    /// The day last chosen in the picker, for coming back to it.
    pub other_day: Option<LocalDate>,
    pub section: Option<Id>,
    /// The text in the "where" field. The first match is the choice, until
    /// `section` is one made in the filtered list.
    pub filter: String,
    pub chosen_in_filter: bool,
    /// The date picker is open, with the last typed date's error.
    pub picker: Option<Option<String>>,
    /// The quick-add window's task, once it is submitted: there is no
    /// second one.
    pub added: Option<Added>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Added {
    pub id: Id,
    /// The store refused it: the next `Submit` saves this task again.
    pub failed: bool,
}

impl Picks {
    /// Its task is being saved, or is saved and the window about to close.
    fn saving(&self) -> bool {
        self.added.is_some_and(|a| !a.failed)
    }

    /// The filter chooses the place: nothing was chosen in its list.
    fn filtering(&self) -> bool {
        !self.filter.trim().is_empty() && !self.chosen_in_filter
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum When {
    NoDay,
    Day(LocalDate),
    Stash,
}

/// Whether quick add is the sheet here.
pub(crate) fn available(h: &dyn Host) -> bool {
    !placing::available(h)
}

/// What the task gets.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Resolved {
    day: Option<LocalDate>,
    stash: bool,
    section: Id,
}

fn resolve(h: &dyn Host, space: &SpaceData, typed: Option<&Capture>, picks: &Picks) -> Resolved {
    let (typed_day, typed_stash, typed_section) =
        typed.map_or((None, false, None), |c| (c.date, c.stash, c.section));
    let shown = shown_source(h, space);
    let (day, stash) = match picks.when {
        Some(When::NoDay) => (None, false),
        Some(When::Day(date)) => (Some(date), false),
        Some(When::Stash) => (None, true),
        None if typed_day.is_none() && !typed_stash => (None, shown == Some(Source::Stash)),
        None => (typed_day, typed_stash),
    };
    let first_match = || {
        picks
            .filtering()
            .then(|| places(h, space, &picks.filter).first().map(|p| p.section))
            .flatten()
    };
    let section = first_match()
        .or(picks.section.filter(|s| space.section_is_live(*s)))
        .or(typed_section)
        .unwrap_or_else(|| default_section(space, shown.as_ref()));
    Resolved {
        day,
        stash,
        section,
    }
}

/// The source on a phone's screen, `None` on the plan and in the window.
fn shown_source(h: &dyn Host, space: &SpaceData) -> Option<Source> {
    let prefs = h.mobile().then(|| prefs(h))?;
    (!h.capture_only() && prefs.mobile_tab == MobileTab::Sources)
        .then(|| screen::resolve_source(space, &prefs.source))
}

/// The first list of the source on the screen, else the Inbox.
fn default_section(space: &SpaceData, shown: Option<&Source>) -> Id {
    match shown {
        Some(Source::Project { id }) => id
            .parse()
            .ok()
            .and_then(|id| query::project_sections(space, id).first().copied()),
        _ => None,
    }
    .unwrap_or_else(|| inbox_section_id(space.id))
}

// ───────────────────────────── places ─────────────────────────────

struct Place {
    section: Id,
    heading: &'static str,
}

/// The default, the Inbox, the last places used, then every project's
/// sections; each once, and only those matching `filter`.
fn places(h: &dyn Host, space: &SpaceData, filter: &str) -> Vec<Place> {
    let inbox = inbox_section_id(space.id);
    let default = default_section(space, shown_source(h, space).as_ref());
    let projects = query::tree(space)
        .into_iter()
        .filter(|n| n.kind == TreeKind::Project)
        .flat_map(|n| query::project_sections(space, n.id));
    let groups: [(&'static str, Vec<Id>); 3] = [
        ("", vec![default, inbox]),
        ("Recent", recent(h, space)),
        ("Projects", projects.collect()),
    ];
    let words: Vec<String> = filter
        .to_lowercase()
        .split(|c: char| c.is_whitespace() || c == '/' || c == '›')
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    let mut out: Vec<Place> = Vec::new();
    for (title, sections) in groups {
        let mut heading = title;
        for section in sections {
            if out.iter().any(|p| p.section == section) || !matches(space, section, &words) {
                continue;
            }
            out.push(Place {
                section,
                heading: std::mem::take(&mut heading),
            });
        }
    }
    out
}

/// "Home › Week"; the folders come first where another project has the same
/// name ("Family › Home › Week").
fn place_label(space: &SpaceData, section: Id) -> String {
    let home = format::home(space, section);
    let Some(project) = space.project_of_section(section).filter(|p| !p.inbox) else {
        return home;
    };
    let name = |title: &str| title.trim().to_lowercase();
    let shared = space
        .projects
        .values()
        .any(|p| p.id != project.id && name(&p.title) == name(&project.title));
    let path = dialogs::path(space, project.id).replace(" / ", " › ");
    if shared && !path.is_empty() {
        format!("{path} › {home}")
    } else {
        home
    }
}

/// Every word is in the folders', the project's or the section's title.
fn matches(space: &SpaceData, section: Id, words: &[String]) -> bool {
    let home = format::home(space, section);
    let path = space
        .project_of_section(section)
        .map(|p| dialogs::path(space, p.id))
        .unwrap_or_default();
    let haystack = format!("{path} {home}").to_lowercase();
    words.iter().all(|w| haystack.contains(w))
}

/// The sections of this space quick add used last.
fn recent(h: &dyn Host, space: &SpaceData) -> Vec<Id> {
    let inbox = inbox_section_id(space.id);
    used(h)
        .into_iter()
        .filter(|s| *s != inbox && space.section_is_live(*s))
        .take(RECENT)
        .collect()
}

fn used(h: &dyn Host) -> Vec<Id> {
    h.pref(keys::CAPTURE_PLACES)
        .unwrap_or_default()
        .split(',')
        .filter_map(|s| s.parse().ok())
        .collect()
}

/// Remembers a place quick add put a task in (not the Inbox: it is always
/// at hand).
pub(crate) fn remember(h: &mut dyn Host, section: Id) {
    if h.space()
        .is_none_or(|space| section == inbox_section_id(space.id))
    {
        return;
    }
    let mut ids = used(h);
    ids.retain(|&s| s != section);
    ids.insert(0, section);
    ids.truncate(REMEMBERED);
    let value: Vec<String> = ids.iter().map(Id::to_string).collect();
    h.set_pref(keys::CAPTURE_PLACES, value.join(","));
}

// ───────────────────────────── the view ─────────────────────────────

/// What `text` says, also while its title is still missing.
fn parse(text: &str, today: LocalDate, space: &SpaceData) -> (Option<Capture>, bool) {
    match parse_capture(text, today, space) {
        Ok(c) => (Some(c), true),
        Err(_) => (
            parse_capture(&format!("x {text}"), today, space).ok(),
            false,
        ),
    }
}

/// The day of "Another day…": the one chosen, else none.
fn other_day(day: Option<LocalDate>, today: LocalDate) -> Option<LocalDate> {
    day.filter(|d| *d != today && *d != today.add_days(1))
}

/// "When", in order.
fn whens(resolved: &Resolved, today: LocalDate) -> Vec<CaptureWhenVm> {
    let day = |label: &str, date: LocalDate| CaptureWhenVm {
        label: label.to_owned(),
        checked: resolved.day == Some(date),
        when: CaptureWhen::Day {
            date: date.to_string(),
        },
    };
    let other = other_day(resolved.day, today);
    vec![
        CaptureWhenVm {
            label: "No day".to_owned(),
            checked: resolved.day.is_none() && !resolved.stash,
            when: CaptureWhen::NoDay,
        },
        day("Today", today),
        day("Tomorrow", today.add_days(1)),
        CaptureWhenVm {
            label: other.map_or_else(|| "Another day…".to_owned(), format::day_month),
            checked: other.is_some(),
            when: CaptureWhen::PickDay,
        },
        CaptureWhenVm {
            label: "Stash".to_owned(),
            checked: resolved.stash,
            when: CaptureWhen::Stash,
        },
    ]
}

/// The sheet and its summary for `text`; `None` before there is a space.
pub(crate) fn sheet(h: &dyn Host, text: &str, picks: &Picks) -> Option<CaptureSheetVm> {
    let space = h.space().filter(|_| h.is_ready())?;
    let today = h.today();
    let (typed, can_add) = parse(text, today, space);
    let resolved = resolve(h, space, typed.as_ref(), picks);
    let saving = picks.saving();
    let places: Vec<CapturePlaceVm> = places(h, space, &picks.filter)
        .into_iter()
        .map(|p| {
            let project = space.project_of_section(p.section);
            CapturePlaceVm {
                section: p.section.to_string(),
                label: place_label(space, p.section),
                icon: project.map(|p| p.icon.clone()).unwrap_or_default(),
                color: project.and_then(|p| p.color.clone()),
                checked: p.section == resolved.section,
                heading: p.heading.to_owned(),
            }
        })
        .collect();
    Some(CaptureSheetVm {
        title: "Quick add".to_owned(),
        when_label: "When".to_owned(),
        when: whens(&resolved, today),
        picker: picks.picker.as_ref().map(|error| CapturePickerVm {
            selected: resolved.day.map(|d| d.to_string()),
            today: today.to_string(),
            quick: quick_dates(today),
            error: error.clone(),
        }),
        where_label: "Where".to_owned(),
        place: place_label(space, resolved.section),
        filter: picks.filter.clone(),
        filter_placeholder: "Find a project or section".to_owned(),
        empty: if places.is_empty() {
            "No matches.".to_owned()
        } else {
            String::new()
        },
        places,
        notes: typed.as_ref().map(notes).unwrap_or_default(),
        add: if saving { "Saving…" } else { "Add" }.to_owned(),
        can_add: can_add && !saving,
    })
}

/// The nature and the parser's warnings.
fn notes(typed: &Capture) -> Vec<String> {
    let nature = typed.nature.and_then(dialogs::nature_note);
    nature
        .into_iter()
        .chain(typed.warnings.iter().cloned())
        .collect()
}

/// What Enter would create, a line each; nothing before there is a name.
pub(crate) fn preview(h: &dyn Host, text: &str, picks: &Picks) -> Vec<String> {
    let Some(space) = h.space() else {
        return Vec::new();
    };
    let today = h.today();
    let Ok(typed) = parse_capture(text, today, space) else {
        return Vec::new();
    };
    let resolved = resolve(h, space, Some(&typed), picks);
    let mut out = vec![
        format!("Task: {}", typed.title),
        format!("In: {}", place_label(space, resolved.section)),
    ];
    if let Some(date) = resolved.day {
        out.push(format!("On: {}", format::row_day(date, today, false)));
    }
    if resolved.stash {
        out.push("Stashed".to_owned());
    }
    out.extend(notes(&typed));
    out
}

// ───────────────────────────── events ─────────────────────────────

/// The quick-add window shows the sheet before anything opened it.
pub(crate) fn ensure_open(h: &mut dyn Host) {
    if h.capture_only() && !matches!(h.ui().dialog, Some(Dialog::Capture { .. })) {
        edit::open_capture(h, "");
    }
}

/// The open sheet's name and choices.
fn state(h: &dyn Host) -> Option<(String, Picks)> {
    match &h.ui().dialog {
        Some(Dialog::Capture { text, picks }) if available(h) => {
            Some((text.clone(), picks.clone()))
        }
        _ => None,
    }
}

fn set_picks(h: &mut dyn Host, new: Picks) {
    if let Some(Dialog::Capture { picks, .. }) = h.ui_mut().dialog.as_mut() {
        *picks = new;
    }
}

/// The sheet's own dialog events; the others are `dialogs`'.
pub(crate) fn handle(h: &mut dyn Host, event: DialogEvent) {
    ensure_open(h);
    let Some((text, mut picks)) = state(h) else {
        return;
    };
    let today = h.today();
    let Some(space) = h.space().filter(|_| h.is_ready()) else {
        return;
    };
    match event {
        DialogEvent::CaptureWhen { when } => match when {
            CaptureWhen::NoDay => choose(&mut picks, When::NoDay, today),
            CaptureWhen::Stash => choose(&mut picks, When::Stash, today),
            CaptureWhen::Day { date } => match date.trim().parse() {
                Ok(date) => choose(&mut picks, When::Day(date), today),
                Err(_) => picks.picker = Some(Some(format!("Not a date: {}", date.trim()))),
            },
            CaptureWhen::PickDay => {
                picks.picker = match picks.picker {
                    Some(_) => None,
                    None => Some(None),
                }
            }
        },
        DialogEvent::CaptureWhere { section } => match section.parse() {
            Ok(id) if space.section_is_live(id) => choose_place(&mut picks, id),
            _ => return,
        },
        DialogEvent::CaptureFilter { text } => {
            if picks.filter != text {
                picks.filter = text;
                picks.chosen_in_filter = false;
            }
        }
        DialogEvent::CaptureStep { part, forward } => {
            let (typed, _) = parse(&text, today, space);
            let now = resolve(h, space, typed.as_ref(), &picks);
            match part {
                CapturePart::When => {
                    let list = whens(&now, today);
                    let at = list.iter().position(|w| w.checked);
                    match step(at, list.len(), forward).map(|i| &list[i].when) {
                        Some(CaptureWhen::Day { date }) => {
                            if let Ok(date) = date.parse() {
                                choose(&mut picks, When::Day(date), today);
                            }
                        }
                        // A day to start from, with the picker for another.
                        Some(CaptureWhen::PickDay) => {
                            let date = picks.other_day.unwrap_or(today.add_days(2));
                            choose(&mut picks, When::Day(date), today);
                            picks.picker = Some(None);
                        }
                        Some(CaptureWhen::NoDay) => choose(&mut picks, When::NoDay, today),
                        Some(CaptureWhen::Stash) => choose(&mut picks, When::Stash, today),
                        None => {}
                    }
                }
                CapturePart::Place => {
                    let list = places(h, space, &picks.filter);
                    let at = list.iter().position(|p| p.section == now.section);
                    if let Some(i) = step(at, list.len(), forward) {
                        choose_place(&mut picks, list[i].section);
                    }
                }
            }
        }
        _ => return,
    }
    set_picks(h, picks);
    // What was wrong may be what just changed.
    if let Some(editing) = h.ui_mut().editing.as_mut() {
        editing.error = None;
    }
}

/// The next or the previous entry, stopping at the ends; the first one when
/// none is chosen.
fn step(at: Option<usize>, len: usize, forward: bool) -> Option<usize> {
    let last = len.checked_sub(1)?;
    Some(match at {
        None => 0,
        Some(i) if forward => (i + 1).min(last),
        Some(i) => i.saturating_sub(1),
    })
}

fn choose(picks: &mut Picks, when: When, today: LocalDate) {
    if let When::Day(date) = when {
        picks.other_day = other_day(Some(date), today).or(picks.other_day);
    }
    picks.when = Some(when);
    picks.picker = None;
}

fn choose_place(picks: &mut Picks, section: Id) {
    picks.section = Some(section);
    picks.chosen_in_filter = true;
}

/// Escape and Back close an open date picker before the sheet, and nothing
/// while the task is being saved. Whether that was all they do.
pub(crate) fn close_picker(h: &mut dyn Host) -> bool {
    if saving(h) {
        return true;
    }
    match h.ui_mut().dialog.as_mut() {
        Some(Dialog::Capture { picks, .. }) => picks.picker.take().is_some(),
        _ => false,
    }
}

/// Whether the quick-add window waits for the store.
pub(crate) fn saving(h: &dyn Host) -> bool {
    state(h).is_some_and(|(_, picks)| picks.saving())
}

/// The store refused the window's task: the sheet is as it was, for another
/// try.
pub(crate) fn save_failed(h: &mut dyn Host) {
    if let Some(Dialog::Capture { picks, .. }) = h.ui_mut().dialog.as_mut()
        && let Some(added) = picks.added.as_mut()
    {
        added.failed = true;
        edit::set_error(h, strings::SAVE_FAILED.to_owned());
    }
}

/// Adds the task `text` names, as the sheet shows it. Without a name, with a
/// date in the picker that doesn't read or a filter nothing matches, or when it is refused, the sheet
/// stays with the error.
pub(crate) fn add(h: &mut dyn Host, text: &str) -> Cmd {
    let (Some((_, picks)), Some(space)) = (state(h), h.space()) else {
        return Cmd::done();
    };
    if picks.saving() || matches!(picks.picker, Some(Some(_))) {
        return Cmd::done();
    }
    let typed = match parse_capture(text, h.today(), space) {
        Ok(typed) => typed,
        Err(e) => return edit::fail(h, edit::sentence(&e.message)),
    };
    if picks.filtering() && places(h, space, &picks.filter).is_empty() {
        let filter = picks.filter.trim();
        return edit::fail(h, format!("Nothing matches “{filter}”"));
    }
    let to = resolve(h, space, Some(&typed), &picks);
    let new = NewTask {
        section: Some(to.section),
        day: to.day.map(|d| (d, Position::Last)),
        stash: to.stash.then_some(Position::Last),
        ..typed.into_new_task()
    };
    let probe = new.clone();
    if let Err(message) = edit::check(h, move |s, c| ops::create_task(s, c, probe)) {
        return edit::fail(h, message);
    }
    let again = picks.added.map(|a| a.id);
    let (added, cmd) = edit::add_captured(h, new, again);
    if let Some(id) = added {
        remember(h, to.section);
        if h.capture_only() {
            // The window shows this sheet until the store has answered.
            h.ui_mut().dialog = Some(Dialog::Capture {
                text: text.to_owned(),
                picks: Picks {
                    added: Some(Added { id, failed: false }),
                    ..picks
                },
            });
        } else {
            let ui = h.ui_mut();
            ui.editing = None;
            ui.dialog = None;
        }
    }
    cmd
}
