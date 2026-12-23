//! Text the view model shows: dates, counts, command labels and key hints.

use iwilldo_domain::{Id, LocalDate, SpaceData, Weekday};

use crate::event::{CommandId, ListRef, PlanMode, RowRef, SplitDirection};

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MONTHS_LONG: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Nobody in particular: the assignee list and the project form.
pub(crate) const ANYONE: &str = "Anyone";

/// What `RemoveFromList` does to these rows, by the list each is in.
pub(crate) fn remove_label(rows: &[RowRef]) -> &'static str {
    let one = |row: &RowRef| match row.list {
        ListRef::Day { .. } | ListRef::Overdue => "Remove from the day",
        ListRef::Stash => "Unstash",
        ListRef::Trash => "Delete forever",
        _ => "Delete",
    };
    let mut labels = rows.iter().map(one);
    let first = labels.next().unwrap_or("Delete");
    if labels.all(|l| l == first) {
        first
    } else {
        "Remove"
    }
}

/// "Delete 2 items", "Remove 2 items from the day".
pub(crate) fn remove_items_label(rows: &[RowRef]) -> String {
    let label = remove_label(rows);
    let (verb, rest) = label.split_once(' ').unwrap_or((label, ""));
    let items = plural(rows.len(), "item", "items");
    format!("{verb} {items} {rest}").trim_end().to_owned()
}

/// "Home › Week" (the inbox: "Inbox").
pub(crate) fn home(space: &SpaceData, section: Id) -> String {
    match (
        space.sections.get(&section),
        space.project_of_section(section),
    ) {
        (Some(_), Some(p)) if p.inbox => p.title.clone(),
        (Some(s), Some(p)) => format!("{} › {}", p.title, s.title),
        _ => "Inbox".to_owned(),
    }
}

pub(crate) fn plan_mode_label(mode: PlanMode) -> &'static str {
    match mode {
        PlanMode::Today => "Today",
        PlanMode::Week => "Week",
        PlanMode::TwoWeeks => "2 weeks",
        PlanMode::Month => "Month",
    }
}

pub(crate) fn split_label(split: SplitDirection) -> &'static str {
    match split {
        SplitDirection::SideBySide => "Side by side",
        SplitDirection::Stacked => "Stacked",
    }
}

pub(crate) fn weekday_short(day: Weekday) -> &'static str {
    ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][day.index() as usize]
}

pub(crate) fn weekday_long(day: Weekday) -> &'static str {
    [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ][day.index() as usize]
}

fn month(date: LocalDate) -> &'static str {
    MONTHS[date.ymd().1 as usize - 1]
}

/// "Mon 21".
pub(crate) fn day_label(date: LocalDate) -> String {
    format!("{} {}", weekday_short(date.weekday()), date.ymd().2)
}

/// "Mon 21 Dec".
pub(crate) fn day_month(date: LocalDate) -> String {
    format!("{} {}", day_label(date), month(date))
}

/// "Monday, 21 December".
pub(crate) fn long_label(date: LocalDate) -> String {
    let (_, m, d) = date.ymd();
    format!(
        "{}, {d} {}",
        weekday_long(date.weekday()),
        MONTHS_LONG[m as usize - 1]
    )
}

/// "21 Dec", with the year when it isn't `today`'s.
pub(crate) fn short_date(date: LocalDate, today: LocalDate) -> String {
    let (y, _, d) = date.ymd();
    if y == today.ymd().0 {
        format!("{d} {}", month(date))
    } else {
        format!("{d} {} {y}", month(date))
    }
}

/// A row's day where the list isn't a day: "Today", "Tomorrow",
/// "Yesterday", "overdue 3d" (todo before today), "Mon 21" within a week,
/// else "21 Dec".
pub(crate) fn row_day(date: LocalDate, today: LocalDate, done: bool) -> String {
    let delta = today.days_until(date);
    match delta {
        0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        d if d < 0 && !done => format!("overdue {}d", -d),
        -1 => "Yesterday".to_owned(),
        2..=6 => day_label(date),
        _ => short_date(date, today),
    }
}

/// The plan's title: "14 – 27 Dec 2026", "28 Dec 2026 – 10 Jan 2027".
pub(crate) fn range_title(from: LocalDate, to: LocalDate) -> String {
    let (fy, fm, fd) = from.ymd();
    let (ty, tm, td) = to.ymd();
    if fy != ty {
        format!(
            "{fd} {} {fy} – {td} {} {ty}",
            MONTHS[fm as usize - 1],
            MONTHS[tm as usize - 1]
        )
    } else if fm != tm {
        format!(
            "{fd} {} – {td} {} {ty}",
            MONTHS[fm as usize - 1],
            MONTHS[tm as usize - 1]
        )
    } else {
        format!("{fd} – {td} {} {ty}", MONTHS[tm as usize - 1])
    }
}

/// The month plan's title: "December 2026".
pub(crate) fn month_title(date: LocalDate) -> String {
    let (y, m, _) = date.ymd();
    format!("{} {y}", MONTHS_LONG[m as usize - 1])
}

/// "3 overdue" ("" for none).
pub(crate) fn overdue(n: usize) -> String {
    if n == 0 {
        String::new()
    } else {
        format!("{n} overdue")
    }
}

/// "3 left" ("" for none).
pub(crate) fn left(n: usize) -> String {
    if n == 0 {
        String::new()
    } else {
        format!("{n} left")
    }
}

/// "" for zero.
pub(crate) fn count(n: usize) -> String {
    if n == 0 { String::new() } else { n.to_string() }
}

/// "1 task", "3 tasks".
pub(crate) fn tasks(n: usize) -> String {
    plural(n, "task", "tasks")
}

pub(crate) fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// "Deleted 3 days ago · 27 days left" (`deleted`: the local date it was
/// trashed on; calendar days on the device).
pub(crate) fn trashed(deleted: LocalDate, today: LocalDate) -> String {
    let days = deleted.days_until(today).max(0) as usize;
    let ago = match days {
        0 => "Deleted today".to_owned(),
        1 => "Deleted yesterday".to_owned(),
        n => format!("Deleted {n} days ago"),
    };
    let left = 30usize.saturating_sub(days);
    format!("{ago} · {}", plural(left, "day left", "days left"))
}

/// Initials for a chip: the first letters of the first two words (the
/// test host's chips; `data::member_chip` makes the real ones).
#[cfg(test)]
pub(crate) fn initials(name: &str) -> String {
    let letters: String = name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect();
    if letters.is_empty() {
        "?".to_owned()
    } else {
        letters
    }
}

/// A key in display form: `ctrl-j` → `Ctrl-j`, `space` → `Space`.
pub(crate) fn key(key: &str) -> String {
    key.split(' ')
        .map(|chord| {
            let mut parts: Vec<String> = chord.split('-').map(str::to_owned).collect();
            if chord.ends_with('-') {
                // a literal '-' key
                parts.retain(|p| !p.is_empty());
                parts.push("-".to_owned());
            }
            let last = parts.len() - 1;
            parts
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    if i < last || p.len() > 1 {
                        capitalise(p)
                    } else {
                        p.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join("-")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn capitalise(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The first default key of a command, for menus and help.
pub(crate) fn hint(command: CommandId) -> String {
    command
        .default_keys()
        .first()
        .map(|k| key(k))
        .unwrap_or_default()
}

/// A command's label (help, menus, toolbars).
pub(crate) fn label(command: CommandId) -> &'static str {
    use CommandId::*;
    match command {
        FocusDown => "Focus down",
        FocusUp => "Focus up",
        FocusLeft => "Focus left",
        FocusRight => "Focus right",
        ExtendDown => "Extend selection down",
        ExtendUp => "Extend selection up",
        ToggleSelect => "Add or remove from selection",
        Escape => "Clear selection, cancel, close",
        Open => "Open or edit",
        MoveDown => "Move down",
        MoveUp => "Move up",
        MoveLeft => "Move left",
        MoveRight => "Move right",
        NewBelow => "Add task after",
        NewAbove => "Add task before",
        EditTitle => "Edit title",
        EditDescription => "Edit description",
        AddChecklistItem => "Add checklist item",
        QuickAdd => "Quick add",
        ToggleDone => "Toggle done",
        NatureRed => "Must do",
        NatureGreen => "Nice to do",
        NatureUnknown => "Clear nature",
        PickDate => "Schedule date",
        ScheduleToday => "Schedule today",
        Unschedule => "Reset schedule",
        Stash => "Stash",
        MoveToProject => "Move to project",
        ConvertToTemplate => "Convert to template",
        Assign => "Assign to",
        RollOverdue => "Roll overdue to today",
        RemoveFromList => "Remove or delete",
        Trash => "Move to trash",
        RestoreFromTrash => "Restore",
        Copy => "Copy",
        Cut => "Cut",
        Paste => "Paste",
        Undo => "Undo",
        Redo => "Redo",
        Search => "Search",
        ActionMenu => "Action menu",
        Help => "Keyboard shortcuts",
        ToggleStash => "Toggle stash",
        ToggleDetail => "Toggle details",
        ToggleSources => "Toggle sources",
        ToggleZen => "Zen mode",
        TogglePlanMode => "Next plan view",
        PlanToday => "Plan: today",
        PlanWeek => "Plan: week",
        PlanTwoWeeks => "Plan: 2 weeks",
        PlanMonth => "Plan: month",
        ToggleSplit => "Split side by side / stacked",
        GrowPlan => "Grow the plan",
        ShrinkPlan => "Shrink the plan",
        ResetSplit => "Reset the split",
        RotateSources => "Turn the lists",
        RotatePlan => "Turn the plan",
        PrevWeek => "Previous week",
        NextWeek => "Next week",
        ThisWeek => "This week",
        ToggleYours => "Yours / All",
        OpenTrash => "Trash",
        OpenSettings => "Settings",
        Sync => "Sync now",
        ToggleDoneFold => "Fold done tasks",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> LocalDate {
        s.parse().unwrap()
    }

    #[test]
    fn dates_read_naturally() {
        let today = d("2026-12-20");
        assert_eq!(day_label(d("2026-12-21")), "Mon 21");
        assert_eq!(long_label(d("2026-12-21")), "Monday, 21 December");
        assert_eq!(row_day(today, today, false), "Today");
        assert_eq!(row_day(d("2026-12-21"), today, false), "Tomorrow");
        assert_eq!(row_day(d("2026-12-17"), today, false), "overdue 3d");
        assert_eq!(row_day(d("2026-12-19"), today, true), "Yesterday");
        assert_eq!(row_day(d("2026-12-24"), today, false), "Thu 24");
        assert_eq!(row_day(d("2027-01-24"), today, false), "24 Jan 2027");
        assert_eq!(row_day(d("2026-11-02"), today, true), "2 Nov");
        assert_eq!(
            range_title(d("2026-12-14"), d("2026-12-27")),
            "14 – 27 Dec 2026"
        );
        assert_eq!(
            range_title(d("2026-11-30"), d("2026-12-13")),
            "30 Nov – 13 Dec 2026"
        );
        assert_eq!(
            range_title(d("2026-12-28"), d("2027-01-10")),
            "28 Dec 2026 – 10 Jan 2027"
        );
        assert_eq!(month_title(d("2027-01-01")), "January 2027");
    }

    #[test]
    fn overdue_counts_and_none_is_empty() {
        assert_eq!(overdue(0), "");
        assert_eq!(overdue(3), "3 overdue");
    }

    #[test]
    fn keys_display_like_the_fork_guide() {
        assert_eq!(key("ctrl-j"), "Ctrl-j");
        assert_eq!(key("space"), "Space");
        assert_eq!(key("S"), "S");
        assert_eq!(key("g t"), "g t");
        assert_eq!(key("ctrl-shift-z"), "Ctrl-Shift-z");
        assert_eq!(key("\\"), "\\");
        assert_eq!(hint(CommandId::MoveDown), "Ctrl-j");
        assert_eq!(hint(CommandId::ToggleDone), "Space");
    }

    #[test]
    fn every_command_has_a_label_and_a_hint() {
        for &command in CommandId::ALL {
            assert!(!label(command).is_empty());
            assert!(!hint(command).is_empty(), "{command:?}");
        }
    }

    #[test]
    fn trash_ages_count_calendar_days() {
        let today = d("2026-12-20");
        assert_eq!(
            trashed(d("2026-12-17"), today),
            "Deleted 3 days ago · 27 days left"
        );
        assert_eq!(
            trashed(d("2026-12-19"), today),
            "Deleted yesterday · 29 days left"
        );
        assert_eq!(trashed(today, today), "Deleted today · 30 days left");
        assert_eq!(initials("idan reed"), "IR");
        assert_eq!(initials(""), "?");
    }
}
