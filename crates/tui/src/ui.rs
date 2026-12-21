//! Drawing: the two lists side by side, then a notice line and the
//! input/help line. Follows the terminal palette (no hard-coded colours
//! beyond red for problems).

use iwilldo_config::Keymap;
use iwilldo_spike_core::{CommandId, ListVm};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, List, ListItem, Paragraph},
};

use crate::app::{ADD_KEY, App, Mode, QUIT_KEY};

pub fn draw(frame: &mut Frame, app: &App) {
    let notices: Vec<&str> = app
        .notices
        .iter()
        .map(String::as_str)
        .chain(app.vm.error.as_deref())
        .collect();
    let [lists, notice_area, bottom] = Layout::vertical([
        Constraint::Min(3),
        Constraint::Length(u16::try_from(notices.len()).unwrap_or(u16::MAX)),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    if app.vm.loaded {
        let columns =
            Layout::horizontal(vec![
                Constraint::Ratio(1, app.vm.lists.len().max(1) as u32);
                app.vm.lists.len()
            ])
            .split(lists);
        for (list, area) in app.vm.lists.iter().zip(columns.iter()) {
            draw_list(frame, list, *area);
        }
    } else {
        frame.render_widget(Paragraph::new("loading…").block(Block::bordered()), lists);
    }

    frame.render_widget(
        Paragraph::new(
            notices
                .iter()
                .map(|n| Line::styled(*n, Style::new().fg(Color::Red)))
                .collect::<Vec<_>>(),
        ),
        notice_area,
    );

    match &app.mode {
        Mode::Adding(text) => {
            let prompt = "Add to Inbox: ";
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(prompt, Style::new().add_modifier(Modifier::BOLD)),
                    Span::raw(text.as_str()),
                ])),
                bottom,
            );
            let x = bottom.x + (prompt.chars().count() + text.chars().count()) as u16;
            frame.set_cursor_position((x.min(bottom.right().saturating_sub(1)), bottom.y));
        }
        Mode::Normal => frame.render_widget(
            Paragraph::new(help(&app.keymap)).style(Style::new().add_modifier(Modifier::DIM)),
            bottom,
        ),
    }
}

fn draw_list(frame: &mut Frame, list: &ListVm, area: Rect) {
    let has_focus = list.tasks.iter().any(|t| t.focused);
    let title = format!(" {} ({}) ", list.title, list.tasks.len());
    let title_style = if has_focus {
        Style::new().add_modifier(Modifier::BOLD)
    } else {
        Style::new()
    };
    let items: Vec<ListItem> = list
        .tasks
        .iter()
        .map(|task| {
            let marker = if task.focused { "› " } else { "  " };
            let check = if task.done { "[x] " } else { "[ ] " };
            let mut style = Style::new();
            if task.done {
                style = style.add_modifier(Modifier::DIM | Modifier::CROSSED_OUT);
            }
            if task.focused {
                style = style.add_modifier(Modifier::REVERSED);
            }
            ListItem::new(Line::from(vec![
                Span::raw(marker),
                Span::styled(format!("{check}{}", task.title), style),
            ]))
        })
        .collect();
    frame.render_widget(
        List::new(items).block(Block::bordered().title(Span::styled(title, title_style))),
        area,
    );
}

/// One line of help, from the keymap (so remaps show).
fn help(keymap: &Keymap) -> String {
    let keys = |command: CommandId| {
        let keys: Vec<&str> = keymap
            .bindings()
            .filter(|(_, c)| *c == command)
            .map(|(k, _)| k)
            .collect();
        keys.join("/")
    };
    let mut parts = vec![format!("{ADD_KEY} add"), format!("{QUIT_KEY} quit")];
    for (command, label) in [
        (CommandId::FocusNext, "down"),
        (CommandId::FocusPrev, "up"),
        (CommandId::FocusOtherList, "other list"),
        (CommandId::ToggleDone, "done"),
        (CommandId::MoveDown, "move down"),
        (CommandId::MoveUp, "move up"),
        (CommandId::MoveToOtherList, "move across"),
    ] {
        let keys = keys(command);
        if !keys.is_empty() {
            parts.push(format!("{keys} {label}"));
        }
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use iwilldo_spike_core::{ListId, TaskVm, ViewModel};
    use ratatui::{Terminal, backend::TestBackend};

    use super::*;

    fn task(id: &str, title: &str, done: bool, focused: bool) -> TaskVm {
        TaskVm {
            id: id.into(),
            title: title.into(),
            done,
            focused,
        }
    }

    fn sample() -> ViewModel {
        ViewModel {
            loaded: true,
            lists: vec![
                ListVm {
                    id: ListId::Inbox,
                    title: "Inbox".into(),
                    tasks: vec![
                        task("1", "Buy milk", false, false),
                        task("2", "Write the M0 report", false, true),
                    ],
                },
                ListVm {
                    id: ListId::Today,
                    title: "Today".into(),
                    tasks: vec![task("3", "Call the plumber", true, false)],
                },
            ],
            server: String::new(),
            error: None,
        }
    }

    fn render(app: &App, width: u16, height: u16) -> Terminal<TestBackend> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| draw(f, app)).unwrap();
        terminal
    }

    #[test]
    fn lists_with_data_and_focus() {
        let mut app = App::new(Keymap::default(), Vec::new());
        app.vm = sample();
        let terminal = render(&app, 72, 8);
        insta::assert_snapshot!(terminal.backend());
        // The focused row is reversed, not just marked.
        let buffer = terminal.backend().buffer();
        let row = (0..8)
            .find(|y| {
                (0..72)
                    .map(|x| buffer[(x, *y)].symbol())
                    .collect::<String>()
                    .contains("Write the M0")
            })
            .unwrap();
        let x = (0..72).find(|x| buffer[(*x, row)].symbol() == "W").unwrap();
        assert!(buffer[(x, row)].modifier.contains(Modifier::REVERSED));
    }

    #[test]
    fn adding_shows_the_input_line() {
        let mut app = App::new(Keymap::default(), Vec::new());
        app.vm = sample();
        app.mode = Mode::Adding("Water the plants".into());
        insta::assert_snapshot!(render(&app, 72, 8).backend());
    }

    #[test]
    fn loading_and_problems() {
        let app = App::new(
            Keymap::default(),
            vec!["keymap: bad key \"hyper-q\"".into()],
        );
        insta::assert_snapshot!(render(&app, 60, 6).backend());
    }

    #[test]
    fn help_follows_the_keymap() {
        let loaded = iwilldo_config::parse("[keymap]\nx = \"toggle_done\"\nh = \"none\"\n");
        let help = help(&loaded.config.keymap);
        assert!(help.contains("space/x done"), "{help}");
        assert!(help.contains("l other list"), "{help}");
    }
}
