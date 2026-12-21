//! Quick capture (PLAN §5, new in IWillDo): one line, parsed the same in
//! every shell, `iwilldo add`, the widgets and the share targets:
//!
//! `title @today|@tomorrow|@mon..@sun|@YYYY-MM-DD #project[/section] !r|!g +stash`
//!
//! - Tokens may appear anywhere; everything else, in order and with single
//!   spaces, is the title. A token that doesn't parse stays in the title and
//!   adds a warning.
//! - `@mon`…`@sun`: the next such day after today (today itself is `@today`).
//! - `#project` matches a project title case-insensitively, exact match
//!   first, then a unique prefix; `/section` likewise within it; quotes
//!   allow spaces (`#"Home stuff"/Week`). No section: the project's first.
//! - `!r` red (must), `!g` green (nice); `+stash` stashes.
//! - No `#`: the inbox. An empty title is an error.
//!
//! In detail:
//! - A word is a token when it starts with `@` or `#` followed by a letter
//!   or digit (or, for `#`, a quote), or with `!` or `+` followed by a
//!   letter; so `#,`, `+1`, `Wow!!` and `C#` are title text. Keywords are
//!   case-insensitive; weekdays may also be spelled out (`@monday`).
//! - In a `#` token, quotes group (`#"Home stuff"/"Week 2"`) and the first
//!   unquoted `/` separates the section; `#Home/` means no section.
//! - A project that matches nothing, or several projects equally, leaves the
//!   token in the title and the task in the inbox. A section that matches
//!   nothing, or several, sends the task to the project's first section
//!   (the token is used up); so does a project without sections, to the
//!   inbox. Each case adds a warning.
//! - A repeated kind of token (two dates, two natures, two projects): the
//!   last one counts, with a warning.

use crate::date::{LocalDate, Weekday};
use crate::error::{DomainError, DomainResult};
use crate::ids::Id;
use crate::model::{Nature, Project, Section};
use crate::ops::{NewTask, Position};
use crate::space::SpaceData;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capture {
    pub title: String,
    pub date: Option<LocalDate>,
    /// The resolved section (`None` = inbox).
    pub section: Option<Id>,
    pub nature: Option<Nature>,
    pub stash: bool,
    /// Human-readable notes about tokens that didn't parse or match.
    pub warnings: Vec<String>,
}

/// A whitespace-separated word of the input (a `#` word may hold quoted
/// spaces), as typed.
struct Word {
    text: String,
    /// A `#` word whose quote never closed (it then ends at the first space).
    unclosed: bool,
}

fn words(input: &str) -> Vec<Word> {
    let chars: Vec<char> = input.chars().collect();
    let mut words = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        let plain_end = |mut j: usize| {
            while j < chars.len() && !chars[j].is_whitespace() {
                j += 1;
            }
            j
        };
        if chars[i] == '#' {
            let mut quoted = false;
            let mut j = i;
            while j < chars.len() && (quoted || !chars[j].is_whitespace()) {
                if chars[j] == '"' {
                    quoted = !quoted;
                }
                j += 1;
            }
            if quoted {
                let end = plain_end(i);
                words.push(Word {
                    text: chars[start..end].iter().collect(),
                    unclosed: true,
                });
                i = end;
                continue;
            }
            i = j;
        } else {
            i = plain_end(i);
        }
        words.push(Word {
            text: chars[start..i].iter().collect(),
            unclosed: false,
        });
    }
    words
}

fn weekday(name: &str) -> Option<Weekday> {
    Some(match name {
        "mon" | "monday" => Weekday::Monday,
        "tue" | "tuesday" => Weekday::Tuesday,
        "wed" | "wednesday" => Weekday::Wednesday,
        "thu" | "thursday" => Weekday::Thursday,
        "fri" | "friday" => Weekday::Friday,
        "sat" | "saturday" => Weekday::Saturday,
        "sun" | "sunday" => Weekday::Sunday,
        _ => return None,
    })
}

fn parse_date(body: &str, today: LocalDate) -> Option<LocalDate> {
    let lower = body.to_lowercase();
    match lower.as_str() {
        "today" => Some(today),
        "tomorrow" => Some(today.add_days(1)),
        _ => {
            if let Some(day) = weekday(&lower) {
                let ahead = (day.index() as i32 - today.weekday().index() as i32).rem_euclid(7);
                return Some(today.add_days(if ahead == 0 { 7 } else { ahead }));
            }
            body.parse().ok()
        }
    }
}

/// `#` token body → (project, section), quotes removed. `None` when the
/// project name is empty.
fn parse_path(body: &str) -> Option<(String, Option<String>)> {
    let mut project = String::new();
    let mut section: Option<String> = None;
    let mut quoted = false;
    for c in body.chars() {
        match c {
            '"' => quoted = !quoted,
            '/' if !quoted && section.is_none() => section = Some(String::new()),
            _ => match section.as_mut() {
                Some(s) => s.push(c),
                None => project.push(c),
            },
        }
    }
    let project = project.trim().to_owned();
    if project.is_empty() {
        return None;
    }
    let section = section
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    Some((project, section))
}

enum Match<T> {
    One(T),
    Several(Vec<String>),
    None,
}

/// Exact case-insensitive title match first, then a unique prefix.
fn resolve<'a, T: Copy>(
    items: impl Iterator<Item = (&'a str, T)> + Clone,
    query: &str,
) -> Match<T> {
    let query = query.to_lowercase();
    for exact in [true, false] {
        let found: Vec<(&str, T)> = items
            .clone()
            .filter(|(title, _)| {
                let title = title.trim().to_lowercase();
                if exact {
                    title == query
                } else {
                    title.starts_with(&query)
                }
            })
            .collect();
        match found.len() {
            0 => continue,
            1 => return Match::One(found[0].1),
            _ => {
                let mut names: Vec<String> =
                    found.iter().map(|(t, _)| t.trim().to_owned()).collect();
                names.sort();
                return Match::Several(names);
            }
        }
    }
    Match::None
}

fn sections_of<'a>(space: &'a SpaceData, project: &Project) -> Vec<&'a Section> {
    let mut sections: Vec<&Section> = space
        .sections
        .values()
        .filter(|s| s.project == project.id)
        .collect();
    sections.sort_by(|a, b| (&a.key, a.id).cmp(&(&b.key, b.id)));
    sections
}

fn quoted(s: &str) -> String {
    format!("\u{201c}{s}\u{201d}")
}

/// What a `#` token resolved to.
enum Destination {
    /// A section, or the inbox (`None`), with the token used up.
    Section(Option<Id>),
    /// No project matched: the token stays in the title.
    Unmatched,
}

fn destination(
    space: &SpaceData,
    project: &str,
    section: Option<&str>,
    warnings: &mut Vec<String>,
) -> Destination {
    let projects = space.projects.values().map(|p| (p.title.as_str(), p));
    let project = match resolve(projects, project) {
        Match::One(p) => p,
        Match::Several(names) => {
            warnings.push(format!(
                "{} matches several projects ({}); the task goes to the Inbox",
                quoted(project),
                names.join(", ")
            ));
            return Destination::Unmatched;
        }
        Match::None => {
            warnings.push(format!(
                "No project matches {}; the task goes to the Inbox",
                quoted(project)
            ));
            return Destination::Unmatched;
        }
    };
    let sections = sections_of(space, project);
    let Some(first) = sections.first() else {
        warnings.push(format!(
            "{} has no sections; the task goes to the Inbox",
            quoted(&project.title)
        ));
        return Destination::Section(None);
    };
    let Some(section) = section else {
        return Destination::Section(Some(first.id));
    };
    let candidates = sections.iter().map(|s| (s.title.as_str(), s.id));
    match resolve(candidates, section) {
        Match::One(id) => Destination::Section(Some(id)),
        Match::Several(names) => {
            warnings.push(format!(
                "{} matches several sections of {} ({}); the task goes to {}",
                quoted(section),
                quoted(&project.title),
                names.join(", "),
                quoted(&first.title)
            ));
            Destination::Section(Some(first.id))
        }
        Match::None => {
            warnings.push(format!(
                "No section of {} matches {}; the task goes to {}",
                quoted(&project.title),
                quoted(section),
                quoted(&first.title)
            ));
            Destination::Section(Some(first.id))
        }
    }
}

pub fn parse_capture(input: &str, today: LocalDate, space: &SpaceData) -> DomainResult<Capture> {
    let mut capture = Capture::default();
    let mut title: Vec<String> = Vec::new();
    let mut date_token: Option<String> = None;
    let mut nature_token: Option<String> = None;
    let mut project_token: Option<String> = None;
    let mut stashed = false;

    fn replaced(kind: &str, previous: Option<String>, word: &str, warnings: &mut Vec<String>) {
        if let Some(previous) = previous {
            warnings.push(format!(
                "Several {kind}s ({previous}, {word}); using {word}"
            ));
        }
    }

    for word in words(input) {
        let text = word.text;
        let mut chars = text.chars();
        let sigil = chars.next().expect("words are non-empty");
        let body = chars.as_str();
        let next = body.chars().next();
        let next_is_letter = next.is_some_and(char::is_alphabetic);
        let next_is_alphanumeric = next.is_some_and(char::is_alphanumeric);
        match sigil {
            '@' if next_is_alphanumeric => match parse_date(body, today) {
                Some(date) => {
                    replaced(
                        "date",
                        date_token.replace(text.clone()),
                        &text,
                        &mut capture.warnings,
                    );
                    capture.date = Some(date);
                }
                None => {
                    capture.warnings.push(format!(
                        "{} is not a date (use @today, @tomorrow, @mon…@sun or @YYYY-MM-DD); it stays in the title",
                        quoted(&text)
                    ));
                    title.push(text);
                }
            },
            '#' if next_is_alphanumeric || next == Some('"') => {
                if word.unclosed {
                    capture.warnings.push(format!(
                        "{} has an unclosed quote; it stays in the title",
                        quoted(&text)
                    ));
                    title.push(text);
                    continue;
                }
                let Some((project, section)) = parse_path(body) else {
                    capture.warnings.push(format!(
                        "{} names no project; it stays in the title",
                        quoted(&text)
                    ));
                    title.push(text);
                    continue;
                };
                match destination(space, &project, section.as_deref(), &mut capture.warnings) {
                    Destination::Section(section) => {
                        replaced(
                            "project",
                            project_token.replace(text.clone()),
                            &text,
                            &mut capture.warnings,
                        );
                        capture.section = section;
                    }
                    Destination::Unmatched => title.push(text),
                }
            }
            '!' if next_is_letter => {
                let nature = match body.to_lowercase().as_str() {
                    "r" => Some(Nature::Red),
                    "g" => Some(Nature::Green),
                    _ => None,
                };
                match nature {
                    Some(nature) => {
                        replaced(
                            "nature",
                            nature_token.replace(text.clone()),
                            &text,
                            &mut capture.warnings,
                        );
                        capture.nature = Some(nature);
                    }
                    None => {
                        capture.warnings.push(format!(
                            "{} is not a nature (use !r or !g); it stays in the title",
                            quoted(&text)
                        ));
                        title.push(text);
                    }
                }
            }
            '+' if next_is_letter => {
                if body.eq_ignore_ascii_case("stash") {
                    stashed = true;
                } else {
                    capture.warnings.push(format!(
                        "{} is not +stash; it stays in the title",
                        quoted(&text)
                    ));
                    title.push(text);
                }
            }
            _ => title.push(text),
        }
    }

    capture.title = title.join(" ");
    capture.stash = stashed;
    if capture.title.is_empty() {
        return Err(DomainError::invalid("Title is empty"));
    }
    Ok(capture)
}

impl Capture {
    /// The task to create: appended to its section, day and stash.
    pub fn into_new_task(self) -> NewTask {
        NewTask {
            title: self.title,
            nature: self.nature.unwrap_or_default(),
            section: self.section,
            position: Position::Last,
            day: self.date.map(|date| (date, Position::Last)),
            stash: self.stash.then_some(Position::Last),
            ..NewTask::default()
        }
    }
}
