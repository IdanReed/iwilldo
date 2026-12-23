//! The capture sheet (docs/layout.md §Quick add): quick add where there are
//! no panes to place a task in. The typed name fills "when" and "where" with
//! what its syntax says; a choice made by hand wins over it until the sheet
//! closes. What the sheet shows as chosen is what the task gets
//! ([`resolve`]).

use iwilldo_domain::capture::{Capture, parse_capture};
use iwilldo_domain::ids::inbox_section_id;
use iwilldo_domain::query::{self, TreeKind};
use iwilldo_domain::{Id, LocalDate, SpaceData};

use crate::event::{CaptureWhen, MobileTab, Source};
use crate::view_model::{CapturePickerVm, CapturePlaceVm, CaptureSheetVm, CaptureWhenVm};

use super::dialogs;
use super::format;
use super::host::Host;
use super::placing;
use super::screen;
use super::state::{keys, prefs};
use super::view::quick_dates;

/// Recent places shown.
const RECENT: usize = 5;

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
        let filtering = !picks.filter.trim().is_empty() && !picks.chosen_in_filter;
        filtering
            .then(|| places(h, space, &picks.filter).first().map(|p| p.section))
            .flatten()
    };
    let section = first_match()
        .or(picks.section.filter(|s| space.sections.contains_key(s)))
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
        .filter(|s| *s != inbox && space.sections.contains_key(s))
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
    let places: Vec<CapturePlaceVm> = places(h, space, &picks.filter)
        .into_iter()
        .map(|p| {
            let project = space.project_of_section(p.section);
            CapturePlaceVm {
                section: p.section.to_string(),
                label: format::home(space, p.section),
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
        place: format::home(space, resolved.section),
        filter: picks.filter.clone(),
        filter_placeholder: "Find a project or section".to_owned(),
        empty: if places.is_empty() {
            "No matches.".to_owned()
        } else {
            String::new()
        },
        places,
        notes: typed.as_ref().map(notes).unwrap_or_default(),
        add: "Add".to_owned(),
        can_add,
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
        format!("In: {}", format::home(space, resolved.section)),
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
