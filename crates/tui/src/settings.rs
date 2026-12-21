//! The settings overlay and the welcome screen as lines of items (PLAN §5
//! matrix "Settings": account, server, members and invites, agent tokens,
//! spaces). The core's `SettingsVm` says what there is; each actionable
//! line answers with the `SettingsEvent` its button would send in the GUI.
//! The cursor over the lines and the text being typed into a prompt are the
//! shell's, like a form's focus and typed text.

use iwilldo_core::{
    Event,
    event::{SettingsEvent, ThemeChoice},
    view_model::{AccountVm, SettingsVm, SyncState, ViewModel},
};

/// How a piece of text is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Muted,
    Bold,
    Danger,
    Heading,
    Sync(SyncState),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seg {
    pub text: String,
    pub tone: Tone,
    /// A chip's colour (a preset key or `#rrggbb`).
    pub color: Option<String>,
}

fn seg(text: impl Into<String>, tone: Tone) -> Seg {
    Seg {
        text: text.into(),
        tone,
        color: None,
    }
}

/// A text prompt a settings action asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prompt {
    ProfileName,
    ProfileColor { name: String },
    ServerUrl,
    ServerIssuer { url: String },
    RenameSpace,
    Invite,
    CreateSpace,
    CreateToken,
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
    /// Put this on the clipboard (the new token).
    Copy(String),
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
}

impl Item {
    fn heading(text: impl Into<String>) -> Item {
        Item {
            segs: vec![seg(text, Tone::Heading)],
            act: None,
            hint: String::new(),
            indent: false,
        }
    }

    fn text(segs: Vec<Seg>) -> Item {
        Item {
            segs,
            act: None,
            hint: String::new(),
            indent: true,
        }
    }

    fn button(label: impl Into<String>, act: Act) -> Item {
        let label = label.into();
        Item {
            hint: format!("Enter: {}", label.trim_end_matches('…').to_lowercase()),
            segs: vec![seg(label, Tone::Bold)],
            act: Some(act),
            indent: true,
        }
    }

    fn with_hint(mut self, hint: &str) -> Item {
        self.hint = hint.to_owned();
        self
    }

    fn blank() -> Item {
        Item {
            segs: Vec::new(),
            act: None,
            hint: String::new(),
            indent: false,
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
                    text: name.clone(),
                    tone: Tone::Bold,
                    color: color.clone(),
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
                    text: format!("{} ", member.chip.short),
                    tone: Tone::Bold,
                    color: member.chip.color.clone(),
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
            out.push(Item::button("Copy it", Act::Copy(token.clone())));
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
    out.push(Item::heading("Appearance"));
    out.push(
        Item::button(
            format!("Theme: {} (the desktop app's)", theme_name(settings.theme)),
            Act::Send(S::SetTheme {
                theme: next_theme(settings.theme),
            }),
        )
        .with_hint("Enter: next theme (System, Light, Dark)"),
    );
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
