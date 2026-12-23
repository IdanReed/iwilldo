//! The settings overlay and the welcome screen as lines of items (PLAN §5
//! matrix "Settings": account, server, members and invites, agent tokens,
//! spaces). The core's `SettingsVm` says what there is; each actionable
//! line answers with the `SettingsEvent` its button would send in the GUI.
//! The cursor over the lines and the text being typed into a prompt are the
//! shell's, like a form's focus and typed text.

use iwilldo_core::{
    Event,
    event::{Flow, PlanMode, SettingsEvent, SplitDirection, ThemeChoice},
    view_model::{AccountVm, ArrangementVm, PaletteChoiceVm, SettingsVm, SyncState, ViewModel},
};

/// How a piece of text is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Muted,
    Bold,
    Danger,
    Heading,
    /// The side a switch is on.
    Chosen,
    Sync(SyncState),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seg {
    pub text: String,
    pub tone: Tone,
    /// A chip's colour (a preset key or `#rrggbb`).
    pub color: Option<String>,
    /// A swatch: its own text colour and background, whatever the screen's.
    /// Drawn only where the themes are.
    pub paint: Option<(String, String)>,
}

fn seg(text: impl Into<String>, tone: Tone) -> Seg {
    Seg {
        text: text.into(),
        tone,
        color: None,
        paint: None,
    }
}

fn swatch(text: &str, fg: &str, bg: &str) -> Seg {
    Seg {
        paint: Some((fg.to_owned(), bg.to_owned())),
        ..seg(text, Tone::Plain)
    }
}

/// A text prompt a settings action asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prompt {
    ProfileName,
    ProfileColor {
        name: String,
    },
    ServerUrl,
    ServerIssuer {
        url: String,
    },
    RenameSpace,
    Invite,
    CreateSpace,
    CreateToken,
    /// The plan's share of one arrangement.
    PlanShare {
        split: SplitDirection,
        mode: PlanMode,
    },
}

impl Prompt {
    /// The prompt's label.
    pub fn label(&self) -> &'static str {
        match self {
            Prompt::ProfileName => "Your name",
            Prompt::ProfileColor { .. } => {
                "Your colour (red orange yellow green teal blue purple pink, #rrggbb, or empty)"
            }
            Prompt::ServerUrl => "Server URL",
            Prompt::ServerIssuer { .. } => "OIDC issuer URL",
            Prompt::RenameSpace => "Space name",
            Prompt::Invite => "Invite (Authentik username)",
            Prompt::CreateSpace => "New space's name",
            Prompt::CreateToken => "Token name (e.g. claude-code)",
            Prompt::PlanShare { .. } => "The plan's share in percent (15 to 85)",
        }
    }

    /// The answer to a submitted prompt: an event, or the next prompt (with
    /// its starting text).
    pub fn submit(self, text: &str, vm: &ViewModel) -> Answer {
        let text = text.to_owned();
        let send = |e| Answer::Send(Event::Settings(e));
        match self {
            Prompt::ProfileName => {
                let color = match settings_vm(vm).map(|s| &s.account) {
                    Some(AccountVm::SignedIn { color, .. }) => color.clone().unwrap_or_default(),
                    _ => String::new(),
                };
                Answer::Next(Prompt::ProfileColor { name: text }, color)
            }
            Prompt::ProfileColor { name } => send(SettingsEvent::SetProfile { name, color: text }),
            Prompt::ServerUrl => {
                let issuer = settings_vm(vm)
                    .and_then(|s| s.issuer.clone())
                    .unwrap_or_default();
                Answer::Next(Prompt::ServerIssuer { url: text }, issuer)
            }
            Prompt::ServerIssuer { url } => send(SettingsEvent::SetServer { url, issuer: text }),
            Prompt::RenameSpace => send(SettingsEvent::RenameSpace { name: text }),
            Prompt::Invite => send(SettingsEvent::Invite { username: text }),
            Prompt::CreateSpace => send(SettingsEvent::CreateSpace { name: text }),
            Prompt::CreateToken => send(SettingsEvent::CreateToken { name: text }),
            Prompt::PlanShare { split, mode } => {
                match text.trim().trim_end_matches('%').trim_end().parse() {
                    Ok(share) => send(SettingsEvent::SetArrangement {
                        split,
                        mode,
                        sources: None,
                        plan: None,
                        plan_share: Some(share),
                    }),
                    // Not a number: ask again.
                    Err(_) => Answer::Next(Prompt::PlanShare { split, mode }, text),
                }
            }
        }
    }
}

/// What a submitted prompt leads to.
#[derive(Debug)]
pub enum Answer {
    Send(Event),
    Next(Prompt, String),
}

/// What activating a line does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Send(SettingsEvent),
    /// Ask for text first (with this starting text).
    Prompt(Prompt, String),
}

/// One line of the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub segs: Vec<Seg>,
    pub act: Option<Act>,
    /// What Enter does here (the status line shows it).
    pub hint: String,
    /// Indented under its heading.
    pub indent: bool,
    /// The parts of a table's row that do something, left to right: the
    /// cursor also moves between them. `act` is the first one's.
    pub cells: Vec<Cell>,
}

/// One part of a table's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Its place in the row's `segs`.
    pub segs: std::ops::Range<usize>,
    pub act: Act,
    pub hint: String,
    /// What a click on each of its `segs` does.
    pub clicks: Vec<Act>,
    /// What `-` and `+` do here.
    pub steps: Option<(SettingsEvent, SettingsEvent)>,
}

impl Item {
    fn heading(text: impl Into<String>) -> Item {
        Item {
            segs: vec![seg(text, Tone::Heading)],
            act: None,
            hint: String::new(),
            indent: false,
            cells: Vec::new(),
        }
    }

    fn text(segs: Vec<Seg>) -> Item {
        Item {
            segs,
            act: None,
            hint: String::new(),
            indent: true,
            cells: Vec::new(),
        }
    }

    fn button(label: impl Into<String>, act: Act) -> Item {
        let label = label.into();
        Item {
            hint: format!("Enter: {}", label.trim_end_matches('…').to_lowercase()),
            segs: vec![seg(label, Tone::Bold)],
            act: Some(act),
            indent: true,
            cells: Vec::new(),
        }
    }

    fn with_hint(mut self, hint: &str) -> Item {
        self.hint = hint.to_owned();
        self
    }

    /// What a click on the line does, outside a table's cells: a theme is
    /// picked at once. Any other line only gets the highlight, so that a
    /// stray click revokes no token and resets nothing.
    pub fn click(&self) -> Option<&Act> {
        self.act.as_ref().filter(|act| {
            matches!(
                act,
                Act::Send(SettingsEvent::SetPalette { .. } | SettingsEvent::SetTheme { .. })
            )
        })
    }

    fn blank() -> Item {
        Item {
            segs: Vec::new(),
            act: None,
            hint: String::new(),
            indent: false,
            cells: Vec::new(),
        }
    }
}

pub fn settings_vm(vm: &ViewModel) -> Option<&SettingsVm> {
    match &vm.overlay {
        Some(iwilldo_core::view_model::OverlayVm::Settings(s)) => Some(s),
        _ => None,
    }
}

fn theme_name(theme: ThemeChoice) -> &'static str {
    match theme {
        ThemeChoice::System => "System",
        ThemeChoice::Light => "Light",
        ThemeChoice::Dark => "Dark",
    }
}

fn next_theme(theme: ThemeChoice) -> ThemeChoice {
    match theme {
        ThemeChoice::System => ThemeChoice::Light,
        ThemeChoice::Light => ThemeChoice::Dark,
        ThemeChoice::Dark => ThemeChoice::System,
    }
}

/// The settings overlay's lines.
pub fn items(vm: &ViewModel, settings: &SettingsVm) -> Vec<Item> {
    use SettingsEvent as S;
    let mut out = vec![Item::heading("Account")];
    let signed_in = matches!(settings.account, AccountVm::SignedIn { .. });
    match &settings.account {
        AccountVm::SignedOut => {
            out.push(Item::text(vec![seg("Signed out", Tone::Muted)]));
            out.push(Item::button("Sign in", Act::Send(S::SignIn)));
        }
        AccountVm::SigningIn => out.push(Item::text(vec![seg(
            "Signing in… finish in your browser",
            Tone::Muted,
        )])),
        AccountVm::SignedIn { name, email, color } => {
            out.push(Item::text(vec![
                seg("Signed in as ", Tone::Plain),
                Seg {
                    color: color.clone(),
                    ..seg(name.clone(), Tone::Bold)
                },
                seg(format!(" <{email}>"), Tone::Muted),
            ]));
            let colour = color.clone().unwrap_or_else(|| "no colour".to_owned());
            out.push(
                Item::button(
                    format!("Profile: {name} · {colour}"),
                    Act::Prompt(Prompt::ProfileName, name.clone()),
                )
                .with_hint("Enter: change your name and colour"),
            );
            out.push(Item::button("Sign out…", Act::Send(S::SignOut)));
        }
    }

    out.push(Item::blank());
    out.push(Item::heading("Sync"));
    out.push(Item::text(vec![seg(
        vm.sync.label.clone(),
        Tone::Sync(vm.sync.state),
    )]));
    if signed_in {
        out.push(Item::button("Sync now", Act::Send(S::SyncNow)));
    }
    match &settings.issuer {
        Some(issuer) => out.push(
            Item::button(
                format!("Server: {} · issuer: {issuer}", settings.server_url),
                Act::Prompt(Prompt::ServerUrl, settings.server_url.clone()),
            )
            .with_hint("Enter: change the server and issuer (debug build)"),
        ),
        None => out.push(Item::text(vec![
            seg("Server: ", Tone::Muted),
            seg(settings.server_url.clone(), Tone::Plain),
        ])),
    }

    if let Some(space) = &settings.space {
        out.push(Item::blank());
        let owner = if space.is_owner { " (you own it)" } else { "" };
        out.push(Item::heading(format!("Space: {}{owner}", space.name)));
        if space.is_owner {
            out.push(Item::button(
                "Rename…",
                Act::Prompt(Prompt::RenameSpace, space.name.clone()),
            ));
        }
        for member in &space.members {
            let mut segs = vec![
                Seg {
                    color: member.chip.color.clone(),
                    ..seg(format!("{} ", member.chip.short), Tone::Bold)
                },
                seg(member.chip.label.clone(), Tone::Plain),
                seg(format!("  {}", member.email), Tone::Muted),
            ];
            let mut tags = Vec::new();
            if member.is_owner {
                tags.push("owner");
            }
            if member.is_you {
                tags.push("you");
            }
            if !tags.is_empty() {
                segs.push(seg(format!("  {}", tags.join(" · ")), Tone::Muted));
            }
            let mut item = Item::text(segs);
            if space.is_owner && !member.is_owner && !member.is_you {
                item.segs.push(seg("  remove…", Tone::Bold));
                item.act = Some(Act::Send(S::RemoveMember {
                    user: member.user.clone(),
                }));
                item.hint = format!("Enter: remove {} from the space", member.chip.label);
            }
            out.push(item);
        }
        for invite in &space.invites {
            let mut item = Item::text(vec![
                seg("invited ", Tone::Muted),
                seg(invite.clone(), Tone::Plain),
            ]);
            if space.is_owner {
                item.segs.push(seg("  cancel", Tone::Bold));
                item.act = Some(Act::Send(S::CancelInvite {
                    username: invite.clone(),
                }));
                item.hint = format!("Enter: cancel the invite for {invite}");
            }
            out.push(item);
        }
        if space.is_owner {
            out.push(Item::button(
                "Invite by username…",
                Act::Prompt(Prompt::Invite, String::new()),
            ));
            let mut delete = Item::button("Delete this space…", Act::Send(S::DeleteSpace));
            delete.segs[0].tone = Tone::Danger;
            out.push(delete);
        }
    }

    if signed_in || vm.space.as_ref().is_some_and(|s| !s.others.is_empty()) {
        out.push(Item::blank());
        out.push(Item::heading("Spaces"));
        if let Some(space) = &vm.space {
            out.push(Item::text(vec![
                seg("Now: ", Tone::Muted),
                seg(space.name.clone(), Tone::Plain),
            ]));
            for other in &space.others {
                out.push(Item::button(
                    format!("Switch to {}", other.name),
                    Act::Send(S::SwitchSpace {
                        space: other.id.clone(),
                    }),
                ));
            }
        }
        if signed_in {
            out.push(Item::button(
                "Create a space…",
                Act::Prompt(Prompt::CreateSpace, String::new()),
            ));
        }
    }

    if signed_in {
        out.push(Item::blank());
        out.push(Item::heading("Agent tokens"));
        if let Some(token) = &settings.new_token {
            out.push(Item::text(vec![seg(
                "New token (shown only now; copy it):",
                Tone::Plain,
            )]));
            out.push(Item::text(vec![seg(token.clone(), Tone::Bold)]));
            out.push(Item::button("Copy it", Act::Send(S::CopyToken)));
            out.push(Item::button("Done (hide it)", Act::Send(S::DismissToken)));
        }
        for token in &settings.tokens {
            out.push(
                Item {
                    act: Some(Act::Send(S::RevokeToken {
                        agent: token.agent.clone(),
                    })),
                    ..Item::text(vec![
                        seg(token.name.clone(), Tone::Plain),
                        seg(format!("  {}", token.created), Tone::Muted),
                        seg("  revoke", Tone::Bold),
                    ])
                }
                .with_hint(&format!("Enter: revoke {}", token.name)),
            );
        }
        if settings.tokens.is_empty() && settings.new_token.is_none() {
            out.push(Item::text(vec![seg("No tokens", Tone::Muted)]));
        }
        out.push(Item::button(
            "Create a token…",
            Act::Prompt(Prompt::CreateToken, String::new()),
        ));
    }

    out.push(Item::blank());
    layout(&mut out, &settings.arrangements);
    out.push(Item::blank());
    out.push(Item::heading("Appearance"));
    let shown = settings.palettes.iter().find(|c| c.selected);
    let shown = shown.map_or(String::new(), |c| format!(" (now {})", c.label));
    out.push(
        Item::button(
            format!("Theme: {}{shown}", theme_name(settings.theme)),
            Act::Send(S::SetTheme {
                theme: next_theme(settings.theme),
            }),
        )
        .with_hint("Enter: System (the terminal's side), Light or Dark"),
    );
    out.extend(settings.palettes.iter().map(palette));
    if let Some(error) = &settings.error {
        out.push(Item::blank());
        out.push(Item::text(vec![seg(error.clone(), Tone::Danger)]));
    }
    out.push(Item::blank());
    out.push(Item {
        indent: false,
        ..Item::text(vec![seg(settings.about.clone(), Tone::Muted)])
    });
    out
}

/// The table's columns after the arrangement's name.
const NAME: usize = 26;
const SWITCH: usize = 16;

/// The Layout section: every arrangement a row, with its two switches and
/// the plan's share.
fn layout(out: &mut Vec<Item>, arrangements: &[ArrangementVm]) {
    if arrangements.is_empty() {
        return;
    }
    out.push(Item::heading("Layout"));
    out.push(Item::text(vec![seg(
        format!(
            "  {:NAME$}{:SWITCH$}{:SWITCH$}Plan's share",
            "", "Lists run", "Days run"
        ),
        Tone::Muted,
    )]));
    out.extend(arrangements.iter().map(arrangement));
    out.push(
        Item::button(
            "Reset the layout",
            Act::Send(SettingsEvent::ResetArrangements),
        )
        .with_hint("Enter: every direction, share and pane size back to the defaults"),
    );
}

fn arrangement(a: &ArrangementVm) -> Item {
    let set = |sources, plan, plan_share| SettingsEvent::SetArrangement {
        split: a.split,
        mode: a.mode,
        sources,
        plan,
        plan_share,
    };
    let mark = if a.current { "● " } else { "  " };
    let name = NAME - 2;
    let mut segs = vec![
        seg(mark, Tone::Chosen),
        seg(format!("{:name$}", a.label), Tone::Plain),
    ];
    let mut cells = Vec::new();
    let mut switch =
        |segs: &mut Vec<Seg>, what: &str, now: Flow, run: &dyn Fn(Flow) -> SettingsEvent| {
            let start = segs.len();
            let side = |text: &str, on: bool| {
                if on {
                    seg(format!("[{text}]"), Tone::Chosen)
                } else {
                    seg(format!(" {text} "), Tone::Muted)
                }
            };
            segs.push(side("Across", now == Flow::Across));
            segs.push(side("Down", now == Flow::Down));
            cells.push(Cell {
                segs: start..segs.len(),
                act: Act::Send(run(turn(now))),
                hint: format!("Enter: run the {what} {}", flow_name(turn(now))),
                // Each word is its own switch.
                clicks: [Flow::Across, Flow::Down]
                    .map(|flow| Act::Send(run(flow)))
                    .into(),
                steps: None,
            });
            segs.push(seg("  ", Tone::Plain));
        };
    switch(&mut segs, "lists", a.sources, &|flow| {
        set(Some(flow), None, None)
    });
    match a.plan {
        Some(plan) => {
            switch(&mut segs, "days", plan, &|flow| set(None, Some(flow), None));
        }
        None => segs.push(seg(format!("{:SWITCH$}", " a calendar"), Tone::Muted)),
    }
    let less = set(None, None, Some(a.plan_share.saturating_sub(5)));
    let more = set(None, None, Some(a.plan_share + 5));
    let ask = Act::Prompt(
        Prompt::PlanShare {
            split: a.split,
            mode: a.mode,
        },
        a.plan_share.to_string(),
    );
    let start = segs.len();
    segs.extend([
        seg("− ", Tone::Muted),
        seg(format!("{:>2}%", a.plan_share), Tone::Plain),
        seg(" +", Tone::Muted),
    ]);
    cells.push(Cell {
        segs: start..segs.len(),
        clicks: vec![
            Act::Send(less.clone()),
            ask.clone(),
            Act::Send(more.clone()),
        ],
        act: ask,
        hint: "- and +: the plan's share · Enter: type it".to_owned(),
        steps: Some((less, more)),
    });
    Item {
        act: cells.first().map(|c| c.act.clone()),
        cells,
        ..Item::text(segs)
    }
}

fn turn(flow: Flow) -> Flow {
    match flow {
        Flow::Across => Flow::Down,
        Flow::Down => Flow::Across,
    }
}

fn flow_name(flow: Flow) -> &'static str {
    match flow {
        Flow::Across => "across",
        Flow::Down => "down",
    }
}

/// One theme, with a swatch of its panes, a task and its accent.
fn palette(choice: &PaletteChoiceVm) -> Item {
    let c = &choice.palette;
    let mark = if choice.selected { "● " } else { "  " };
    Item {
        segs: vec![
            seg(mark, Tone::Chosen),
            seg(format!("{:18}", choice.label), Tone::Plain),
            swatch("  ", &c.text, &c.tree),
            swatch("  ", &c.text, &c.lists),
            swatch("▌", &c.must, &c.card),
            swatch("Task ", &c.text, &c.card),
            swatch("2d ", &c.muted, &c.card),
            swatch("  ", &c.text, &c.plan),
            swatch(" ● ", &c.on_accent, &c.accent),
        ],
        act: Some(Act::Send(SettingsEvent::SetPalette { name: choice.name })),
        ..Item::text(Vec::new())
    }
    .with_hint(&format!("Enter: use {}", choice.label))
}

/// The welcome screen's lines (no account and no data yet).
pub fn welcome(debug: bool) -> Vec<Item> {
    let mut out = vec![
        Item::heading("Welcome to IWillDo"),
        Item::text(vec![seg(
            "Sign in with your IWillDo account to sync your tasks.",
            Tone::Plain,
        )]),
        Item::blank(),
        Item::button("Sign in", Act::Send(SettingsEvent::SignIn))
            .with_hint("Enter: sign in in your browser"),
    ];
    if debug {
        out.push(
            Item::button(
                "Server and issuer… (debug build)",
                Act::Prompt(Prompt::ServerUrl, String::new()),
            )
            .with_hint("Enter: point this build at another server"),
        );
    }
    out
}

/// The indices of the lines that do something.
pub fn actionable(items: &[Item]) -> Vec<usize> {
    items
        .iter()
        .enumerate()
        .filter(|(_, i)| i.act.is_some())
        .map(|(i, _)| i)
        .collect()
}

/// What the cursor is on in `item`: the cell of a table's row (the last one
/// if the row has fewer), or nothing for any other line.
pub fn cell(item: &Item, at: usize) -> Option<&Cell> {
    item.cells.get(at).or(item.cells.last())
}
