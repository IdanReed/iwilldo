//! The forms the core hands over whole: the repeat-rule editor
//! (`DialogVm::Rule`) and the project form (`DialogVm::Project`). The shell
//! edits a copy of the form (as it keeps typed text) and answers with the
//! whole form (`DialogEvent::Rule` / `DialogEvent::Project`); the core
//! checks it, and keeps the dialog open with its error when it refuses.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use iwilldo_core::{
    event::{ProjectForm, RuleEnd, RuleFreq, RuleSpec},
    view_model::ChoiceVm,
};

use crate::edit::{Edited, LineEditor};

/// What a key did to a form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormKey {
    Submit,
    Cancel,
    /// The form changed (redraw).
    Changed,
    Ignored,
}

pub const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
pub const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const FREQS: [RuleFreq; 4] = [
    RuleFreq::Daily,
    RuleFreq::Weekly,
    RuleFreq::Monthly,
    RuleFreq::Yearly,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndKind {
    Never,
    Count,
    Until,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleField {
    Freq,
    Interval,
    Weekdays,
    Month,
    MonthDay,
    End,
    Count,
    Until,
}

/// The repeat-rule editor's working copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleForm {
    pub freq: RuleFreq,
    pub interval: LineEditor,
    /// 0 = Monday … 6 = Sunday, sorted.
    pub weekdays: Vec<u32>,
    /// The weekday the cursor is on.
    pub weekday: usize,
    /// 1..=12.
    pub month: u32,
    pub month_day: LineEditor,
    pub end: EndKind,
    pub count: LineEditor,
    pub until: LineEditor,
    pub field: RuleField,
}

fn number(n: Option<u32>) -> LineEditor {
    LineEditor::new(&n.map(|n| n.to_string()).unwrap_or_default())
}

fn parse(e: &LineEditor) -> u32 {
    e.text().trim().parse().unwrap_or(0)
}

impl RuleForm {
    pub fn new(spec: &RuleSpec) -> RuleForm {
        let (end, count, until) = match &spec.end {
            RuleEnd::Never => (EndKind::Never, None, String::new()),
            RuleEnd::Count { count } => (EndKind::Count, Some(*count), String::new()),
            RuleEnd::Until { date } => (EndKind::Until, None, date.clone()),
        };
        let mut weekdays = spec.weekdays.clone();
        weekdays.sort_unstable();
        weekdays.dedup();
        RuleForm {
            freq: spec.freq,
            interval: number(Some(spec.interval)),
            weekdays,
            weekday: 0,
            month: spec.month.filter(|m| (1..=12).contains(m)).unwrap_or(1),
            month_day: number(spec.month_day),
            end,
            count: number(count.or(Some(1))),
            until: LineEditor::new(&until),
            field: RuleField::Freq,
        }
    }

    /// The fields this frequency and end show, in order.
    pub fn fields(&self) -> Vec<RuleField> {
        let mut out = vec![RuleField::Freq, RuleField::Interval];
        match self.freq {
            RuleFreq::Weekly => out.push(RuleField::Weekdays),
            RuleFreq::Monthly => out.push(RuleField::MonthDay),
            RuleFreq::Yearly => out.extend([RuleField::Month, RuleField::MonthDay]),
            RuleFreq::Daily => {}
        }
        out.push(RuleField::End);
        match self.end {
            EndKind::Count => out.push(RuleField::Count),
            EndKind::Until => out.push(RuleField::Until),
            EndKind::Never => {}
        }
        out
    }

    /// The form as the core's `RuleSpec` (numbers as typed; the core checks
    /// them).
    pub fn spec(&self) -> RuleSpec {
        let day = (!self.month_day.text().trim().is_empty()).then(|| parse(&self.month_day));
        RuleSpec {
            freq: self.freq,
            interval: parse(&self.interval),
            weekdays: if self.freq == RuleFreq::Weekly {
                self.weekdays.clone()
            } else {
                Vec::new()
            },
            month_day: match self.freq {
                RuleFreq::Monthly | RuleFreq::Yearly => day,
                _ => None,
            },
            month: (self.freq == RuleFreq::Yearly).then_some(self.month),
            end: match self.end {
                EndKind::Never => RuleEnd::Never,
                EndKind::Count => RuleEnd::Count {
                    count: parse(&self.count),
                },
                EndKind::Until => RuleEnd::Until {
                    date: self.until.text().trim().to_owned(),
                },
            },
        }
    }

    fn step_field(&mut self, by: isize) -> FormKey {
        let fields = self.fields();
        let at = fields.iter().position(|f| *f == self.field).unwrap_or(0);
        let next = (at as isize + by).clamp(0, fields.len() as isize - 1) as usize;
        if next == at {
            return FormKey::Ignored;
        }
        self.field = fields[next];
        FormKey::Changed
    }

    fn toggle_weekday(&mut self, day: u32) {
        match self.weekdays.iter().position(|d| *d == day) {
            Some(i) => {
                self.weekdays.remove(i);
            }
            None => {
                self.weekdays.push(day);
                self.weekdays.sort_unstable();
            }
        }
    }

    /// Up/Down, Tab/Shift-Tab (and `j`/`k`) move between fields; Left/Right
    /// (and `h`/`l`) change a choice or step a number; `+`/`-` step a
    /// number; Space or `1`–`7` toggle weekdays; digits type numbers and
    /// the end date; Enter saves; Esc cancels.
    pub fn handle(&mut self, key: &KeyEvent) -> FormKey {
        let shift_tab = key.code == KeyCode::BackTab
            || (key.code == KeyCode::Tab && key.modifiers.contains(KeyModifiers::SHIFT));
        match key.code {
            KeyCode::Enter => return FormKey::Submit,
            KeyCode::Esc => return FormKey::Cancel,
            _ if shift_tab => return self.step_field(-1),
            KeyCode::Tab | KeyCode::Down | KeyCode::Char('j') => return self.step_field(1),
            KeyCode::Up | KeyCode::Char('k') => return self.step_field(-1),
            _ => {}
        }
        let dir: i64 = match key.code {
            KeyCode::Left | KeyCode::Char('h') | KeyCode::Char('-') => -1,
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Char('+') => 1,
            _ => 0,
        };
        match self.field {
            RuleField::Freq if dir != 0 => {
                let at = FREQS.iter().position(|f| *f == self.freq).unwrap_or(0) as i64;
                self.freq = FREQS[(at + dir).rem_euclid(4) as usize];
                FormKey::Changed
            }
            RuleField::End if dir != 0 => {
                let kinds = [EndKind::Never, EndKind::Count, EndKind::Until];
                let at = kinds.iter().position(|k| *k == self.end).unwrap_or(0) as i64;
                self.end = kinds[(at + dir).rem_euclid(3) as usize];
                FormKey::Changed
            }
            RuleField::Month if dir != 0 => {
                self.month = ((i64::from(self.month) - 1 + dir).rem_euclid(12) + 1) as u32;
                FormKey::Changed
            }
            RuleField::Weekdays => match key.code {
                _ if dir != 0 => {
                    self.weekday = (self.weekday as i64 + dir).rem_euclid(7) as usize;
                    FormKey::Changed
                }
                KeyCode::Char(' ') => {
                    self.toggle_weekday(self.weekday as u32);
                    FormKey::Changed
                }
                KeyCode::Char(c @ '1'..='7') => {
                    self.toggle_weekday(c as u32 - '1' as u32);
                    FormKey::Changed
                }
                _ => FormKey::Ignored,
            },
            RuleField::Interval | RuleField::MonthDay | RuleField::Count => {
                let editor = match self.field {
                    RuleField::Interval => &mut self.interval,
                    RuleField::MonthDay => &mut self.month_day,
                    _ => &mut self.count,
                };
                if matches!(key.code, KeyCode::Char('+' | '-' | 'h' | 'l'))
                    || (dir != 0 && !key.modifiers.contains(KeyModifiers::CONTROL))
                {
                    let n = (i64::from(parse(editor)) + dir).max(1);
                    editor.set(&n.to_string());
                    return FormKey::Changed;
                }
                match key.code {
                    KeyCode::Char(c) if !c.is_ascii_digit() => FormKey::Ignored,
                    _ => edited(editor.handle(key, false)),
                }
            }
            RuleField::Until => match key.code {
                KeyCode::Char(c) if !(c.is_ascii_digit() || c == '-') => FormKey::Ignored,
                _ => edited(self.until.handle(key, false)),
            },
            _ => FormKey::Ignored,
        }
    }
}

fn edited(e: Edited) -> FormKey {
    match e {
        Edited::Changed | Edited::Moved => FormKey::Changed,
        Edited::Ignored => FormKey::Ignored,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectField {
    Title,
    Icon,
    Color,
    Custom,
    Assignee,
}

/// The project form's working copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectFormState {
    pub title: LineEditor,
    pub icon: LineEditor,
    /// 0: no colour; 1..=n: `colors[i - 1]`; n + 1: a custom `#rrggbb`.
    pub color: usize,
    pub custom: LineEditor,
    pub colors: Vec<String>,
    /// The members' user ids (`ChoiceVm::id`), in the dialog's order.
    members: Vec<String>,
    /// 0: nobody (a shared project); i: `members[i - 1]`.
    pub assignee: usize,
    pub field: ProjectField,
}

impl ProjectFormState {
    pub fn new(form: &ProjectForm, colors: &[String], members: &[ChoiceVm]) -> ProjectFormState {
        let color = form.color.trim();
        let (index, custom) = match colors.iter().position(|c| c == color) {
            Some(i) => (i + 1, String::new()),
            None if color.is_empty() => (0, String::new()),
            None => (colors.len() + 1, color.to_owned()),
        };
        ProjectFormState {
            title: LineEditor::new(&form.title),
            icon: LineEditor::new(&form.icon),
            color: index,
            custom: LineEditor::new(&custom),
            colors: colors.to_vec(),
            members: members.iter().map(|m| m.id.clone()).collect(),
            assignee: members
                .iter()
                .position(|m| !m.id.is_empty() && m.id == form.default_assignee)
                .map_or(0, |i| i + 1),
            field: ProjectField::Title,
        }
    }

    pub fn fields(&self) -> Vec<ProjectField> {
        let mut out = vec![ProjectField::Title, ProjectField::Icon, ProjectField::Color];
        if self.color == self.colors.len() + 1 {
            out.push(ProjectField::Custom);
        }
        out.push(ProjectField::Assignee);
        out
    }

    /// The colour as the form sends it.
    pub fn color_value(&self) -> String {
        match self.color {
            0 => String::new(),
            i if i <= self.colors.len() => self.colors[i - 1].clone(),
            _ => self.custom.text().trim().to_owned(),
        }
    }

    /// The member picked as the default assignee, if any.
    pub fn assignee<'a>(&self, members: &'a [ChoiceVm]) -> Option<&'a ChoiceVm> {
        self.assignee.checked_sub(1).and_then(|i| members.get(i))
    }

    pub fn form(&self) -> ProjectForm {
        ProjectForm {
            title: self.title.text().to_owned(),
            icon: self.icon.text().trim().to_owned(),
            color: self.color_value(),
            default_assignee: self
                .assignee
                .checked_sub(1)
                .and_then(|i| self.members.get(i))
                .cloned()
                .unwrap_or_default(),
        }
    }

    fn step_field(&mut self, by: isize) -> FormKey {
        let fields = self.fields();
        let at = fields.iter().position(|f| *f == self.field).unwrap_or(0);
        let next = (at as isize + by).clamp(0, fields.len() as isize - 1) as usize;
        if next == at {
            return FormKey::Ignored;
        }
        self.field = fields[next];
        FormKey::Changed
    }

    /// Up/Down and Tab/Shift-Tab move between fields; Left/Right pick the
    /// colour or the default assignee; text fields edit as usual; Enter
    /// saves; Esc cancels.
    pub fn handle(&mut self, key: &KeyEvent) -> FormKey {
        let shift_tab = key.code == KeyCode::BackTab
            || (key.code == KeyCode::Tab && key.modifiers.contains(KeyModifiers::SHIFT));
        match key.code {
            KeyCode::Enter => return FormKey::Submit,
            KeyCode::Esc => return FormKey::Cancel,
            _ if shift_tab => return self.step_field(-1),
            KeyCode::Tab | KeyCode::Down => return self.step_field(1),
            KeyCode::Up => return self.step_field(-1),
            _ => {}
        }
        let dir: i64 = match key.code {
            KeyCode::Left => -1,
            KeyCode::Right => 1,
            _ => 0,
        };
        match self.field {
            ProjectField::Title => edited(self.title.handle(key, false)),
            ProjectField::Icon => edited(self.icon.handle(key, false)),
            ProjectField::Custom => edited(self.custom.handle(key, false)),
            ProjectField::Color if dir != 0 || key.code == KeyCode::Char(' ') => {
                let n = self.colors.len() as i64 + 2;
                let dir = if dir == 0 { 1 } else { dir };
                self.color = (self.color as i64 + dir).rem_euclid(n) as usize;
                FormKey::Changed
            }
            ProjectField::Assignee
                if (dir != 0 || key.code == KeyCode::Char(' ')) && !self.members.is_empty() =>
            {
                let n = self.members.len() as i64 + 1;
                let dir = if dir == 0 { 1 } else { dir };
                self.assignee = (self.assignee as i64 + dir).rem_euclid(n) as usize;
                FormKey::Changed
            }
            _ => FormKey::Ignored,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn keys(form: &mut RuleForm, codes: &[KeyCode]) {
        for code in codes {
            form.handle(&key(*code));
        }
    }

    #[test]
    fn the_rule_form_edits_every_part_of_a_rule() {
        let mut form = RuleForm::new(&RuleSpec {
            freq: RuleFreq::Daily,
            interval: 1,
            weekdays: Vec::new(),
            month_day: None,
            month: None,
            end: RuleEnd::Never,
        });
        assert_eq!(
            form.fields(),
            [RuleField::Freq, RuleField::Interval, RuleField::End]
        );
        // Weekly, every 2 weeks, on Mon and Thu, 10 times.
        keys(&mut form, &[KeyCode::Right]);
        assert_eq!(form.freq, RuleFreq::Weekly);
        keys(
            &mut form,
            &[KeyCode::Down, KeyCode::Char('+'), KeyCode::Down],
        );
        assert_eq!(form.field, RuleField::Weekdays);
        keys(
            &mut form,
            &[
                KeyCode::Char(' '),
                KeyCode::Char('4'),
                KeyCode::Char('7'),
                KeyCode::Char('7'),
            ],
        );
        keys(&mut form, &[KeyCode::Down, KeyCode::Right, KeyCode::Down]);
        assert_eq!(form.field, RuleField::Count);
        keys(
            &mut form,
            &[
                KeyCode::Backspace,
                KeyCode::Char('1'),
                KeyCode::Char('0'),
                KeyCode::Char('x'),
            ],
        );
        assert_eq!(
            form.spec(),
            RuleSpec {
                freq: RuleFreq::Weekly,
                interval: 2,
                weekdays: vec![0, 3],
                month_day: None,
                month: None,
                end: RuleEnd::Count { count: 10 },
            }
        );
        // Yearly on 24 Dec until a date.
        let mut form = RuleForm::new(&form.spec());
        keys(&mut form, &[KeyCode::Right, KeyCode::Right]);
        assert_eq!(form.freq, RuleFreq::Yearly);
        keys(&mut form, &[KeyCode::Down, KeyCode::Down]);
        assert_eq!(form.field, RuleField::Month);
        keys(&mut form, &[KeyCode::Left, KeyCode::Down]);
        keys(&mut form, &[KeyCode::Char('2'), KeyCode::Char('4')]);
        keys(&mut form, &[KeyCode::Down, KeyCode::Right, KeyCode::Down]);
        assert_eq!(form.field, RuleField::Until);
        for c in "2027-01-31".chars() {
            form.handle(&key(KeyCode::Char(c)));
        }
        let spec = form.spec();
        assert_eq!(spec.month, Some(12));
        assert_eq!(spec.month_day, Some(24));
        assert_eq!(spec.weekdays, Vec::<u32>::new());
        assert_eq!(
            spec.end,
            RuleEnd::Until {
                date: "2027-01-31".into()
            }
        );
        assert_eq!(form.handle(&key(KeyCode::Enter)), FormKey::Submit);
        assert_eq!(form.handle(&key(KeyCode::Esc)), FormKey::Cancel);
    }

    #[test]
    fn the_project_form_edits_title_icon_colour_and_the_default_assignee() {
        let colors: Vec<String> = ["red", "green"].map(String::from).to_vec();
        let member = |id: &str, label: &str| ChoiceVm {
            label: label.into(),
            detail: String::new(),
            icon: String::new(),
            color: None,
            enabled: true,
            checked: false,
            id: id.into(),
            command: None,
            hint: String::new(),
        };
        let members = [member("user-1", "Idan"), member("user-2", "Noa")];
        let mut form = ProjectFormState::new(
            &ProjectForm {
                title: "Home".into(),
                icon: "🏠".into(),
                color: "green".into(),
                default_assignee: "user-1".into(),
            },
            &colors,
            &members,
        );
        assert_eq!(
            form.assignee(&members).map(|m| m.label.as_str()),
            Some("Idan")
        );
        assert_eq!(form.color, 2);
        for c in " stuff".chars() {
            form.handle(&key(KeyCode::Char(c)));
        }
        form.handle(&key(KeyCode::Down));
        form.handle(&key(KeyCode::Backspace));
        for c in "🔧".chars() {
            form.handle(&key(KeyCode::Char(c)));
        }
        form.handle(&key(KeyCode::Tab));
        form.handle(&key(KeyCode::Right));
        assert_eq!(form.fields().len(), 5, "a custom colour shows its field");
        form.handle(&key(KeyCode::Down));
        for c in "#123abc".chars() {
            form.handle(&key(KeyCode::Char(c)));
        }
        form.handle(&key(KeyCode::Down));
        assert_eq!(form.field, ProjectField::Assignee);
        // Idan → Noa → nobody → Idan.
        form.handle(&key(KeyCode::Right));
        assert_eq!(form.form().default_assignee, "user-2");
        form.handle(&key(KeyCode::Right));
        assert_eq!(
            form.form(),
            ProjectForm {
                title: "Home stuff".into(),
                icon: "🔧".into(),
                color: "#123abc".into(),
                default_assignee: String::new(),
            }
        );
        assert_eq!(form.assignee(&members), None);
        form.handle(&key(KeyCode::Char(' ')));
        assert_eq!(form.form().default_assignee, "user-1");
        form.handle(&key(KeyCode::Left));
        form.handle(&key(KeyCode::Left));
        assert_eq!(form.form().default_assignee, "user-2");
        // Back to a preset, then none.
        form.handle(&key(KeyCode::Up));
        form.handle(&key(KeyCode::Up));
        form.handle(&key(KeyCode::Right));
        assert_eq!(form.form().color, "");
        form.handle(&key(KeyCode::Right));
        assert_eq!(form.form().color, "red");
    }
}
