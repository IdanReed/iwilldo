//! The TUI against a real server (testkit's, with dev-oidc), driven by
//! keys: sign-in from the welcome screen, Settings (profile, tokens shown
//! once and copied, invites, members, spaces, sign-out), a shared space's
//! assignees, member colours and Yours/All, and live updates from another
//! device (PLAN §5 matrix: "Settings", "Yours/All, assignee chips, member
//! colours", "Sync status, offline queue, live updates").

mod support;

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use iwilldo_core::{
    Event,
    effects::PlatformOperation,
    event::{AppEvent, PlatformKind, Source},
    view_model::{AccountVm, DialogVm, OverlayVm, Phase, SettingsVm, ViewModel},
};
use iwilldo_runtime::{
    AuthOptions, Browser, Options, Profile, Runtime, SessionStorage, Shell, Timers,
};
use iwilldo_testkit::TestEnv;
use iwilldo_tui::{Action, App};

/// The TUI app on a threaded runtime (as `iwilldo` runs it), signed in
/// headlessly as `user` when it asks.
struct Live {
    app: App,
    rt: Runtime,
    /// What the core put on the clipboard (`Platform::CopyText`).
    copied: Arc<Mutex<Vec<String>>>,
    _dir: tempfile::TempDir,
}

/// Records the clipboard instead of touching the real one.
struct Recorder(Arc<Mutex<Vec<String>>>);

impl Shell for Recorder {
    fn render(&mut self, _: ViewModel) {}

    fn platform(&mut self, operation: &PlatformOperation) -> bool {
        if let PlatformOperation::CopyText { text } = operation {
            self.0.lock().unwrap().push(text.clone());
            return true;
        }
        false
    }
}

impl Live {
    fn open(user: &str) -> Live {
        let dir = tempfile::tempdir().unwrap();
        let mut options = Options::new(
            Profile::at_replica(&dir.path().join("replica.db")),
            PlatformKind::Tui,
        );
        options.debug = true;
        options.timers = Timers::Manual;
        options.auth = AuthOptions::new(
            SessionStorage::memory(None),
            Browser::Headless {
                login_hint: user.to_owned(),
            },
        );
        let copied = Arc::new(Mutex::new(Vec::new()));
        let rt = Runtime::start(options, Recorder(Arc::clone(&copied))).unwrap();
        rt.start_core();
        rt.send(Event::App(AppEvent::Foreground));
        let mut app = App::new(iwilldo_config::Config::default(), Vec::new());
        app.debug = true;
        let mut live = Live {
            app,
            rt,
            copied,
            _dir: dir,
        };
        live.settle();
        live
    }

    fn settle(&mut self) {
        self.rt.flush();
        let actions = self.app.set_view(self.rt.view());
        self.perform(actions);
    }

    fn perform(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Send(e) => {
                    self.rt.send(e);
                    self.settle();
                }
                Action::Quit | Action::ExternalEdit { .. } => panic!("{action:?}"),
            }
        }
    }

    fn keys(&mut self, keys: &str) {
        for k in keys.split(' ').filter(|k| !k.is_empty()) {
            let actions = self.app.on_key(support::key(k));
            self.perform(actions);
        }
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let actions = self.app.on_key(crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char(c),
                crossterm::event::KeyModifiers::NONE,
            ));
            self.perform(actions);
        }
    }

    fn vm(&self) -> &ViewModel {
        &self.app.vm
    }

    fn settings(&self) -> &SettingsVm {
        match &self.vm().overlay {
            Some(OverlayVm::Settings(s)) => s,
            other => panic!("settings aren't open: {other:?}"),
        }
    }

    /// Puts the cursor on the settings line containing `label`, and Enter.
    fn activate(&mut self, label: &str) {
        let items = self.app.items().expect("settings or welcome");
        let acts = iwilldo_tui::settings::actionable(&items);
        let at = acts
            .iter()
            .position(|&i| {
                items[i]
                    .segs
                    .iter()
                    .map(|s| s.text.as_str())
                    .collect::<String>()
                    .contains(label)
            })
            .unwrap_or_else(|| panic!("no line {label:?} in {items:#?}"));
        self.app.cursor = 0;
        for _ in 0..at {
            self.keys("j");
        }
        self.keys("enter");
    }

    /// Answers the open prompt (replacing its starting text).
    fn answer(&mut self, text: &str) {
        self.keys("ctrl-u");
        self.type_text(text);
        self.keys("enter");
    }

    /// Waits (syncing) until the view satisfies `done`.
    fn wait(&mut self, what: &str, done: impl Fn(&ViewModel) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.settle();
            if done(self.vm()) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "never {what}: {:?}",
                self.vm().sync
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn screen(&self) -> String {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 45)).unwrap();
        terminal
            .draw(|f| iwilldo_tui::ui::draw(f, &self.app))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..45)
            .map(|y| {
                (0..160)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn all_titles(vm: &ViewModel) -> Vec<String> {
    vm.sources
        .lists
        .iter()
        .chain(vm.plan.days.iter().map(|d| &d.list))
        .flat_map(|l| l.rows.iter().chain(&l.done))
        .map(|r| r.title.clone())
        .collect()
}

#[test]
fn settings_sharing_and_live_updates_against_the_server() {
    let env = TestEnv::start();
    let mut tui = Live::open("alice");
    assert_eq!(tui.vm().phase, Phase::Welcome);
    assert!(tui.screen().contains("Welcome to IWillDo"));

    // Welcome (debug build): the server and issuer, then sign in.
    tui.activate("Server and issuer");
    tui.answer(&env.base_url());
    tui.answer(env.oidc.url());
    tui.activate("Sign in");
    tui.wait("signed in with a space", |vm| {
        vm.phase == Phase::Ready && vm.space.is_some()
    });
    assert!(tui.screen().contains("Synced"), "{}", tui.screen());

    // Settings: the account, the profile.
    tui.keys("g s");
    assert!(matches!(
        tui.settings().account,
        AccountVm::SignedIn { ref name, .. } if name == "alice"
    ));
    tui.activate("Profile:");
    tui.answer("Alice");
    tui.answer("teal");
    tui.wait("profile saved", |vm| match &vm.overlay {
        Some(OverlayVm::Settings(s)) => matches!(
            &s.account,
            AccountVm::SignedIn { name, color, .. } if name == "Alice" && color.as_deref() == Some("teal")
        ),
        _ => false,
    });

    // An agent token: shown once, copied, hidden, then revoked.
    tui.activate("Create a token");
    tui.answer("claude-code");
    let token = tui.settings().new_token.clone().expect("the new token");
    assert!(tui.screen().contains(&token[..12]));
    tui.activate("Copy it");
    assert_eq!(*tui.copied.lock().unwrap(), [token.as_str()]);
    assert!(tui.screen().contains("Token copied"), "the core's toast");
    tui.activate("Done (hide it)");
    assert!(tui.settings().new_token.is_none());
    assert!(!tui.screen().contains(&token[..12]));
    assert_eq!(tui.settings().tokens.len(), 1);
    tui.activate("claude-code");
    assert!(matches!(tui.vm().dialog, Some(DialogVm::Confirm { .. })));
    assert_eq!(tui.settings().tokens.len(), 1, "not before the answer");
    tui.keys("y");
    assert!(tui.settings().tokens.is_empty(), "{:?}", tui.settings());

    // Invites: one cancelled, one kept for bob.
    tui.activate("Invite by username");
    tui.answer("carol");
    tui.activate("Invite by username");
    tui.answer("bob");
    let space = tui.settings().space.clone().unwrap();
    assert_eq!(space.invites, ["carol", "bob"]);
    tui.activate("carol");
    assert_eq!(tui.settings().space.as_ref().unwrap().invites, ["bob"]);

    // Rename the space.
    tui.activate("Rename");
    tui.answer("Home");
    tui.wait("renamed", |vm| {
        vm.space.as_ref().is_some_and(|s| s.name == "Home")
    });
    tui.keys("esc");

    // Bob signs in on his phone: the invite binds, the space is shared.
    let bob = env.device("bob", "phone");
    let shared = tui.vm().space.as_ref().unwrap().id.clone();
    bob.switch_space(&shared);
    tui.send_sync();
    tui.wait("the space is shared", |vm| {
        vm.space.as_ref().is_some_and(|s| s.shared)
    });

    // Live updates: bob's capture shows up here without a key press.
    bob.select(Source::Inbox);
    bob.capture("From bob");
    bob.sync();
    tui.select_inbox();
    tui.wait("bob's task arrived", |vm| {
        all_titles(vm).contains(&"From bob".to_owned())
    });

    // Assign it to bob (`@`, the member list), then Yours/All (`Y`).
    tui.enter_sources();
    for _ in 0..10 {
        if focused_title(tui.vm()).as_deref() == Some("From bob") {
            break;
        }
        tui.keys("j");
    }
    tui.keys("@");
    let Some(DialogVm::Choose { choices, .. }) = tui.vm().dialog.clone() else {
        panic!("{:?}", tui.vm().dialog);
    };
    let labels: Vec<&str> = choices.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels[0], "Anyone");
    let at = labels
        .iter()
        .position(|l| *l == "bob")
        .expect("bob is a member");
    for _ in 0..at {
        tui.keys("j");
    }
    tui.keys("enter");
    let row = tui
        .vm()
        .sources
        .lists
        .iter()
        .flat_map(|l| &l.rows)
        .find(|r| r.title == "From bob")
        .cloned()
        .unwrap();
    assert_eq!(row.assignee.as_ref().map(|a| a.label.as_str()), Some("bob"));
    assert!(
        tui.screen().contains("All"),
        "the filter shows in a shared space"
    );
    tui.keys("shift-y");
    assert!(tui.vm().space.as_ref().unwrap().yours_only);
    assert!(
        !all_titles(tui.vm()).contains(&"From bob".to_owned()),
        "Yours hides bob's"
    );
    assert!(tui.screen().contains("Yours"));
    tui.keys("shift-y");

    // A project whose default assignee is bob (the project form's member
    // list), set from the keys.
    tui.keys("esc esc esc");
    tui.enter_sources();
    // The tree is the column left of the lists.
    tui.keys("h");
    for _ in 0..20 {
        if tui
            .vm()
            .sources
            .entries
            .iter()
            .any(|e| e.focused && e.title == "Inbox")
        {
            break;
        }
        tui.keys("k");
    }
    tui.keys("o");
    tui.type_text("Garden");
    tui.keys("enter");
    let garden_focused = |tui: &Live| {
        tui.vm()
            .sources
            .entries
            .iter()
            .any(|e| e.focused && e.title == "Garden")
    };
    for step in ["j", "k"] {
        for _ in 0..10 {
            if !garden_focused(&tui) {
                tui.keys(step);
            }
        }
    }
    assert!(garden_focused(&tui), "{:?}", tui.vm().sources.entries);
    let edit_project = |tui: &mut Live| {
        tui.keys("a");
        let Some(DialogVm::Choose { choices, .. }) = tui.vm().dialog.clone() else {
            panic!("{:?}", tui.vm().dialog);
        };
        let at = choices
            .iter()
            .position(|c| c.label.starts_with("Edit project"))
            .expect("Edit project…");
        for _ in 0..at {
            tui.keys("j");
        }
        tui.keys("enter");
    };
    edit_project(&mut tui);
    let Some(DialogVm::Project { form, members, .. }) = tui.vm().dialog.clone() else {
        panic!("{:?}", tui.vm().dialog);
    };
    assert_eq!(form.title, "Garden");
    let bob_id = members
        .iter()
        .find(|m| m.label == "bob")
        .map(|m| m.id.clone())
        .expect("bob in the member list");
    tui.keys("down down down");
    for _ in 0..members.len() + 1 {
        if tui.app.project.as_ref().unwrap().form().default_assignee == bob_id {
            break;
        }
        tui.keys("right");
    }
    assert!(
        tui.screen().contains("Default assignee"),
        "{}",
        tui.screen()
    );
    tui.keys("enter");
    assert!(tui.vm().dialog.is_none(), "{:?}", tui.vm().toast);
    edit_project(&mut tui);
    let Some(DialogVm::Project { form, .. }) = tui.vm().dialog.clone() else {
        panic!("{:?}", tui.vm().dialog);
    };
    assert_eq!(form.default_assignee, bob_id, "saved by the core");
    tui.keys("esc");

    // Remove bob (a confirmation first).
    tui.keys("esc esc g s");
    tui.activate("bob");
    assert!(matches!(tui.vm().dialog, Some(DialogVm::Confirm { .. })));
    tui.keys("enter");
    tui.wait("bob removed", |vm| match &vm.overlay {
        Some(OverlayVm::Settings(s)) => s.space.as_ref().is_some_and(|sp| sp.members.len() == 1),
        _ => false,
    });

    // Another space: create it, then switch back.
    tui.activate("Create a space");
    tui.answer("Work");
    tui.wait("in Work", |vm| {
        vm.space.as_ref().is_some_and(|s| s.name == "Work")
    });
    tui.activate("Switch to Home");
    assert_eq!(tui.vm().space.as_ref().unwrap().name, "Home");

    // Sign out: the core's confirmation.
    tui.activate("Sign out");
    let Some(DialogVm::Confirm { .. }) = &tui.vm().dialog else {
        panic!("{:?}", tui.vm().dialog);
    };
    tui.keys("enter");
    tui.wait("signed out", |vm| vm.phase == Phase::Welcome);
}

fn focused_title(vm: &ViewModel) -> Option<String> {
    vm.sources
        .lists
        .iter()
        .flat_map(|l| l.rows.iter().chain(&l.done))
        .find(|r| r.focused)
        .map(|r| r.title.clone())
}

impl Live {
    /// Into the selected source's lists by keys (`j` focuses the plan when
    /// nothing is focused, then `h` until there).
    fn enter_sources(&mut self) {
        let in_sources = |vm: &ViewModel| {
            vm.sources
                .lists
                .iter()
                .flat_map(|l| l.rows.iter().chain(&l.done))
                .any(|r| r.focused)
        };
        if self.vm().selection.focus.is_none() {
            self.keys("j");
        }
        for _ in 0..10 {
            if in_sources(self.vm()) {
                return;
            }
            self.keys("h");
        }
        panic!("never reached the sources: {:?}", self.vm().selection.focus);
    }

    fn send_sync(&mut self) {
        self.rt
            .send(Event::Settings(iwilldo_core::event::SettingsEvent::SyncNow));
        self.settle();
    }

    fn select_inbox(&mut self) {
        self.rt
            .send(Event::Nav(iwilldo_core::event::NavEvent::SelectSource {
                source: Source::Inbox,
            }));
        self.settle();
    }
}
