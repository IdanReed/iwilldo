//! The fork's dump → [`ImportData`] (PLAN.md §3 "Migration from the live
//! Ido"; `docs/migration.md` has the full mapping and its reasons).
//!
//! Every register of every kept entity becomes one [`Change`] stamped with
//! the same import stamp, `Hlc { wall_ms: now, counter: 0, node }`. Order keys
//! are kept verbatim (the domain accepts the fork's keys). Cut data goes to
//! the legacy archive ([`crate::archive`]); everything else that doesn't map
//! is counted or listed in the [`Report`].
//!
//! Some problems make a dump unimportable as is (an id that is not a UUID,
//! an order key the domain can't hold): [`migrate`] then fails with every
//! such problem listed, and nothing is written.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

use chrono::{DateTime, TimeZone};
use chrono_tz::Tz;
use iwilldo_domain::ids::{inbox_project_id, inbox_section_id, instance_id};
use iwilldo_domain::order_key::MAX_KEY_LEN;
use iwilldo_domain::{
    Assignee, ChecklistField, ChecklistParent, Creator, DayPlacement, Field, FolderField, Home, Id,
    LocalDate, Member, Nature, ProjectField, Role, SectionField, SpaceInfo, TaskField, TaskState,
    TemplateField, TemplateLink,
};
use iwilldo_store::{AgentRecord, ImportData, TokenHash, UserRecord};
use iwilldo_sync::{Change, Hlc, MAX_TEXT_LEN, MAX_TITLE_LEN};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::archive::{self, Archive};
use crate::dump::{SpaceDb, WbdDump};
use crate::model::{self, SpaceRole, TrashSnapshot};
use crate::report::{
    Overflow, Rehomed, Report, RuleChange, SkippedInvite, SkippedSpace, SpaceCounts, SpaceReport,
    StaleTrash, UserTokens,
};

/// The import stamp's node when the caller has none of its own: `"ido-wbd"`
/// in ASCII. Any non-zero node works; node 0 is reserved for generated stamps.
pub const DEFAULT_IMPORT_NODE: u64 = 0x0069_646f_2d77_6264;

/// The project colour presets (`apps/slices/src/space/tables.ts:173-182`).
pub const COLOR_PRESETS: [&str; 8] = [
    "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink",
];

/// The fork's recurring look-back window (`MAX_GENERATION_WINDOW_MS`).
const GENERATION_WINDOW_DAYS: i32 = 14;

/// What the import is stamped with and how instants become dates.
#[derive(Clone, Debug)]
pub struct ImportOptions {
    /// The import time (Unix ms): every register's stamp, and "now" for the
    /// recurring window.
    pub now_ms: i64,
    /// The import stamp's node (non-zero): the server's own node id.
    pub node: u64,
    /// The users' time zone. Templates store real instants (DTSTART, the
    /// generation checkpoint); IWillDo stores local dates.
    pub tz: Tz,
}

impl ImportOptions {
    pub fn stamp(&self) -> Hlc {
        Hlc {
            wall_ms: self.now_ms,
            counter: 0,
            node: self.node,
        }
    }

    /// The local date of a Unix ms instant in [`ImportOptions::tz`].
    pub fn local_date(&self, ms: i64) -> Option<LocalDate> {
        let utc = DateTime::from_timestamp_millis(ms)?;
        let local = utc.with_timezone(&self.tz).date_naive();
        use chrono::Datelike;
        LocalDate::from_ymd(local.year(), local.month(), local.day())
    }

    /// `YYYY-MM-DD HH:MM <zone>` of a Unix ms instant, for the archive.
    pub fn local_time(&self, ms: i64) -> String {
        match self.tz.timestamp_millis_opt(ms).single() {
            Some(t) => t.format("%Y-%m-%d %H:%M %Z").to_string(),
            None => format!("{ms} ms"),
        }
    }
}

/// A finished import: what `import_dataset` writes, the legacy archive and
/// the report.
#[derive(Debug)]
pub struct Migration {
    pub data: ImportData,
    pub archive: Archive,
    pub report: Report,
}

/// The dump can't be imported as is; every problem found is listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrateError {
    pub problems: Vec<String>,
}

impl fmt::Display for MigrateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "the dump can't be imported as is ({} problems):",
            self.problems.len()
        )?;
        for p in &self.problems {
            writeln!(f, "  - {p}")?;
        }
        Ok(())
    }
}

impl std::error::Error for MigrateError {}

/// Maps a dump to IWillDo: [`ImportData`], the legacy archive and the report.
pub fn migrate(dump: &WbdDump, opts: &ImportOptions) -> Result<Migration, MigrateError> {
    let mut importer = Importer::new(dump, opts);
    let data = importer.run();
    if !importer.problems.is_empty() {
        importer.problems.sort();
        importer.problems.dedup();
        return Err(MigrateError {
            problems: importer.problems,
        });
    }
    let mut report = importer.report;
    let archive = archive::build(dump, &importer.imported_spaces, opts, &mut report);
    let archive = archive.with_report(&report);
    Ok(Migration {
        data,
        archive,
        report,
    })
}

// ─────────────────────────────── helpers ───────────────────────────────

/// SHA-256 of a bearer token, as the server stores it.
pub fn token_hash(token: &str) -> TokenHash {
    Sha256::digest(token.as_bytes()).into()
}

/// The fork's `defaultMemberName`: the email's local part.
pub fn default_name(email: &str) -> String {
    match email.split('@').next() {
        Some(local) if !local.is_empty() => local.to_owned(),
        _ => email.to_owned(),
    }
}

/// Makes the placeholder usernames (each email's local part) unique, in
/// the users' order: the first holder keeps the name, every later one gets
/// the first `<name>-<n>` (n = 2, 3, …) that is neither taken nor another
/// user's own local part. `user_by_username` (the admin CLI) then never
/// meets two imported users under one name.
fn unique_usernames(users: &mut [UserRecord]) {
    let natural: BTreeSet<String> = users.iter().map(|u| u.username.clone()).collect();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    for user in users.iter_mut() {
        if taken.insert(user.username.clone()) {
            continue;
        }
        let base = std::mem::take(&mut user.username);
        let mut n = 2u32;
        user.username = loop {
            let candidate = format!("{base}-{n}");
            if !natural.contains(&candidate) && !taken.contains(&candidate) {
                break candidate;
            }
            n += 1;
        };
        taken.insert(user.username.clone());
    }
}

/// A preset key or `#rrggbb`, as the fork's API accepts.
pub fn is_valid_color(color: &str) -> bool {
    COLOR_PRESETS.contains(&color)
        || (color.len() == 7
            && color.starts_with('#')
            && color[1..].bytes().all(|b| b.is_ascii_hexdigit()))
}

/// An order key the domain can hold: non-empty base-62 of at most
/// [`MAX_KEY_LEN`] (the fork's keys, `'0'`-terminated ones included).
pub fn is_importable_key(key: &str) -> bool {
    iwilldo_domain::order_key::is_valid_key(key)
}

/// An ISO-8601 instant from the main database → Unix ms.
pub fn parse_iso_ms(s: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.timestamp_millis())
}

/// Cuts `s` to at most `max` bytes on a character boundary.
fn cut(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// How the fork's RRULE was changed to fit IWillDo (rec-4, PLAN §0).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleNormalised {
    pub rule: String,
    /// Why it changed, or `None` when kept verbatim.
    pub reason: Option<&'static str>,
    /// Whether the fork treated it as sub-daily (its instances' dates are
    /// real instants, not abstract days).
    pub sub_daily: bool,
}

/// The fork's `isDailyOrCoarser` and IWillDo's rule bounds (rec-4, rec-4b),
/// on the rule as rrule.js reads it (lines split, the first two merged;
/// see `shape_rule`):
/// - sub-daily rules (HOURLY, MINUTELY, SECONDLY, or no FREQ) become
///   `FREQ=DAILY;INTERVAL=1`;
/// - times of day (`BYHOUR`, `BYMINUTE`, `BYSECOND`) are dropped, keeping
///   the rest of the rule;
/// - `DTSTART` lines are dropped (the fork overrides them with the
///   template's start, and IWillDo reads only the rule line);
/// - two rule lines (`RRULE`/`EXRULE`/bare) become their merge, as the fork
///   expanded it; a line rrule.js can't read (`EXDATE`, `RDATE`, …) made the
///   fork throw, so that rule becomes `FREQ=DAILY;INTERVAL=1`, not sub-daily;
/// - whatever `recurrence::validate_rule` still rejects becomes
///   `FREQ=DAILY;INTERVAL=1`;
/// - anything else is kept as written (an `RRULE:` prefix included).
pub fn normalise_rule(rule: &str) -> RuleNormalised {
    let n = shape_rule(rule);
    if iwilldo_domain::recurrence::validate_rule(&n.rule).is_ok() {
        return n;
    }
    RuleNormalised {
        rule: iwilldo_domain::recurrence::DEFAULT_RULE.to_owned(),
        reason: Some("a rule IWillDo can't expand (rec-4b): every day instead"),
        sub_daily: n.sub_daily,
    }
}

/// One non-empty line of a rule, as rrule.js 2.8.1's `parseLine` reads it.
enum RuleLine<'a> {
    /// `RRULE:…`, `EXRULE:…` or a bare `KEY=VALUE;…` line: the prefix as
    /// written (`""` for a bare line) and the rest.
    Rule { prefix: &'a str, body: &'a str },
    /// `DTSTART…`: no rule options (the template's start applies).
    Dtstart,
}

/// rrule.js's header (`/^([A-Z]+?)[:;]/` on the upper-cased line): the
/// letters before a leading `:` or `;`, if any. `None` when the fork's
/// `parseString` would throw (`EXDATE`, `RDATE`, any other property).
fn rule_line(line: &str) -> Option<RuleLine<'_>> {
    let letters = line.bytes().take_while(u8::is_ascii_alphabetic).count();
    let header = (letters > 0 && matches!(line.as_bytes().get(letters), Some(b':' | b';')))
        .then(|| line[..letters].to_ascii_uppercase());
    match header.as_deref() {
        None => Some(RuleLine::Rule {
            prefix: "",
            body: line,
        }),
        Some("RRULE" | "EXRULE") => {
            let n = letters + 1;
            if line.as_bytes()[letters] == b':' {
                Some(RuleLine::Rule {
                    prefix: &line[..n],
                    body: &line[n..],
                })
            } else {
                // `RRULE;…`: rrule.js keeps the header as a property name.
                Some(RuleLine::Rule {
                    prefix: "",
                    body: line,
                })
            }
        }
        Some("DTSTART") => Some(RuleLine::Dtstart),
        Some(_) => None,
    }
}

/// `KEY=VALUE` parts of a rule line's body (empty parts skipped).
fn rule_parts(body: &str) -> Vec<(&str, &str)> {
    body.split(';')
        .filter(|p| !p.is_empty())
        .map(|p| p.split_once('=').unwrap_or((p, "")))
        .collect()
}

/// The rrule.js option a property sets (`BYDAY` and `BYWEEKDAY` are one).
fn rule_option(key: &str) -> String {
    let key = key.to_ascii_uppercase();
    if key == "BYWEEKDAY" {
        "BYDAY".to_owned()
    } else {
        key
    }
}

/// The fork's rule as rrule.js 2.8.1 reads it (`RRule.parseString`, which
/// both `isDailyOrCoarser` and the expansion use): the text is split into
/// lines, every non-empty line is parsed (a property it doesn't support
/// throws), and the options of the **first two** lines are merged, the
/// second overriding the first key by key. A `DTSTART` line takes one of
/// the two places but sets no rule option.
fn shape_rule(rule: &str) -> RuleNormalised {
    let trimmed = rule.trim();
    let lines: Vec<&str> = trimmed
        .split('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let Some(parsed) = lines
        .iter()
        .map(|l| rule_line(l))
        .collect::<Option<Vec<_>>>()
    else {
        // The fork's `parseString` threw: it could neither classify nor
        // expand the rule, so no occurrence date is a real instant.
        return RuleNormalised {
            rule: iwilldo_domain::recurrence::DEFAULT_RULE.to_owned(),
            reason: Some(
                "a line rrule.js can't read (EXDATE, RDATE, …), so the fork couldn't expand it (rec-4b): every day instead",
            ),
            sub_daily: false,
        };
    };
    let rule_lines: Vec<(&str, &str)> = parsed[..parsed.len().min(2)]
        .iter()
        .filter_map(|l| match l {
            RuleLine::Rule { prefix, body } => Some((*prefix, *body)),
            RuleLine::Dtstart => None,
        })
        .collect();
    // The merged options, in rrule.js's key order: (option, part as written).
    let mut merged: Vec<(String, (&str, &str))> = Vec::new();
    for (_, body) in &rule_lines {
        for (k, v) in rule_parts(body) {
            let option = rule_option(k);
            match merged.iter_mut().find(|(o, _)| *o == option) {
                Some(slot) => slot.1 = (k, v),
                None => merged.push((option, (k, v))),
            }
        }
    }
    let freq = merged
        .iter()
        .find(|(o, _)| o == "FREQ")
        .map(|(_, (_, v))| v.to_ascii_uppercase());
    let daily_or_coarser = matches!(
        freq.as_deref(),
        Some("YEARLY" | "MONTHLY" | "WEEKLY" | "DAILY")
    );
    if !daily_or_coarser {
        return RuleNormalised {
            rule: iwilldo_domain::recurrence::DEFAULT_RULE.to_owned(),
            reason: Some("sub-daily rule (times are cut): every day instead"),
            sub_daily: true,
        };
    }
    let is_time = |k: &str| {
        ["BYHOUR", "BYMINUTE", "BYSECOND"]
            .iter()
            .any(|t| k.eq_ignore_ascii_case(t))
    };
    let has_time = merged.iter().any(|(o, _)| is_time(o));
    let joined = |parts: &mut dyn Iterator<Item = (&str, &str)>| {
        parts
            .filter(|(k, _)| !is_time(k))
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(";")
    };
    if let [(prefix, body)] = rule_lines.as_slice() {
        // One rule line counts: kept as written, but for times of day.
        if has_time {
            return RuleNormalised {
                rule: format!("{prefix}{}", joined(&mut rule_parts(body).into_iter())),
                reason: Some("time of day (BYHOUR/BYMINUTE/BYSECOND) dropped"),
                sub_daily: false,
            };
        }
        if lines.len() > 2 {
            return RuleNormalised {
                rule: format!("{prefix}{body}"),
                reason: Some(
                    "DTSTART line dropped (the template's start applies, as in the fork); lines after the second ignored, as rrule.js does",
                ),
                sub_daily: false,
            };
        }
        if lines.len() > 1 {
            return RuleNormalised {
                rule: format!("{prefix}{body}"),
                reason: Some("DTSTART line dropped (the template's start applies, as in the fork)"),
                sub_daily: false,
            };
        }
        return RuleNormalised {
            rule: trimmed.to_owned(),
            reason: None,
            sub_daily: false,
        };
    }
    // Two rule lines: their merge, FREQ first.
    let mut parts = merged
        .iter()
        .filter(|(o, _)| o == "FREQ")
        .chain(merged.iter().filter(|(o, _)| o != "FREQ"))
        .map(|(_, part)| *part);
    RuleNormalised {
        rule: joined(&mut parts),
        reason: Some(if has_time {
            "two rule lines merged as rrule.js reads them (the second overrides the first), time of day dropped"
        } else {
            "two rule lines merged as rrule.js reads them (the second overrides the first)"
        }),
        sub_daily: false,
    }
}

/// The daily list ids of every representable date, for entries whose
/// `daily_lists` row is gone (the id is `uuidv5("dailyList/<date>", space)`).
struct DailyListIndex {
    space: Id,
    reverse: Option<HashMap<Id, LocalDate>>,
}

impl DailyListIndex {
    fn new(space: Id) -> Self {
        Self {
            space,
            reverse: None,
        }
    }

    fn date_of(&mut self, list: Id) -> Option<LocalDate> {
        let space = self.space;
        let reverse = self.reverse.get_or_insert_with(|| {
            let mut map = HashMap::new();
            let mut d = LocalDate::MIN;
            loop {
                map.insert(Id::v5(space, "dailyList", &d.to_string()), d);
                if d == LocalDate::MAX {
                    break;
                }
                d = d.add_days(1);
            }
            map
        });
        reverse.get(&list).copied()
    }
}

// ─────────────────────────────── importer ───────────────────────────────

struct Importer<'a> {
    dump: &'a WbdDump,
    opts: &'a ImportOptions,
    stamp: Hlc,
    report: Report,
    problems: Vec<String>,
    /// Fork user ids that exist in `users`.
    users: BTreeSet<String>,
    /// (space id, name) of every imported space, for the archive.
    imported_spaces: Vec<(String, String)>,
}

impl<'a> Importer<'a> {
    fn new(dump: &'a WbdDump, opts: &'a ImportOptions) -> Self {
        let mut report = Report::default();
        report.import.time = opts.local_time(opts.now_ms);
        report.import.now_ms = opts.now_ms;
        report.import.time_zone = opts.tz.name().to_owned();
        report.import.node = format!("{:016x}", opts.node);
        Self {
            dump,
            opts,
            stamp: opts.stamp(),
            report,
            problems: Vec::new(),
            users: dump.main.users.iter().map(|u| u.id.clone()).collect(),
            imported_spaces: Vec::new(),
        }
    }

    fn problem(&mut self, p: String) {
        self.problems.push(p);
    }

    fn warn(&mut self, w: String) {
        self.report.warnings.push(w);
    }

    fn parse_id(&mut self, what: &str, raw: &str) -> Id {
        match raw.parse::<Id>() {
            Ok(id) => id,
            Err(_) => {
                self.problem(format!("{what}: id {raw:?} is not a UUID"));
                Id::NIL
            }
        }
    }

    fn run(&mut self) -> ImportData {
        if self.opts.node == 0 {
            self.problem("the import node must not be 0 (reserved for generated stamps)".into());
        }
        let users = self.users();
        let agents = self.agents();
        self.skipped_main();
        let mut spaces = Vec::new();
        for space in &self.dump.spaces {
            if let Some(imported) = self.space(space) {
                spaces.push(imported);
            }
        }
        self.registry_without_files();
        let r = &mut self.report.imported;
        r.users = users.len();
        r.spaces = spaces.len();
        r.members = spaces
            .iter()
            .map(|(s, _): &(SpaceInfo, _)| s.members.len())
            .sum();
        r.agents = agents.len();
        r.agents_revoked = agents.iter().filter(|(a, _)| a.revoked).count();
        r.agent_tokens = agents.iter().map(|(_, t)| t.len()).sum();
        r.changes = spaces.iter().map(|(_, c)| c.len()).sum();
        ImportData {
            users,
            spaces,
            agents,
        }
    }

    // ── main database ──

    fn users(&mut self) -> Vec<UserRecord> {
        let mut out = Vec::new();
        let mut subs: BTreeMap<String, String> = BTreeMap::new();
        for user in &self.dump.main.users {
            let id = self.parse_id(&format!("user {}", user.email), &user.id);
            let mut sub = user.google_subject.clone().filter(|s| !s.is_empty());
            if let Some(s) = &sub {
                if let Some(first) = subs.get(s) {
                    let w = format!(
                        "user {} has the same OIDC subject as {first}; it is imported without one and binds by email at first sign-in",
                        user.email
                    );
                    self.warn(w);
                    sub = None;
                } else {
                    subs.insert(s.clone(), user.email.clone());
                }
            }
            let mut color = user.color.clone();
            if let Some(c) = &color
                && !is_valid_color(c)
            {
                let w = format!(
                    "user {}: colour {c:?} is neither a preset nor #rrggbb; imported without one",
                    user.email
                );
                self.warn(w);
                color = None;
            }
            let name = user
                .display_name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| default_name(&user.email));
            if sub.is_some() {
                self.report.imported.users_with_subject += 1;
            }
            out.push(UserRecord {
                id,
                sub,
                username: default_name(&user.email),
                email: user.email.clone(),
                name,
                color,
            });
        }
        out.sort_by_key(|u| u.id);
        unique_usernames(&mut out);
        out
    }

    fn agents(&mut self) -> Vec<(AgentRecord, Vec<TokenHash>)> {
        let main = &self.dump.main;
        let agent_ids: BTreeSet<&str> = main.agents.iter().map(|a| a.id.as_str()).collect();
        let mut tokens: BTreeMap<&str, Vec<TokenHash>> = BTreeMap::new();
        let mut plain: BTreeMap<&str, usize> = BTreeMap::new();
        for token in &main.tokens {
            match token.agent_id.as_deref() {
                Some(agent) if agent_ids.contains(agent) => {
                    tokens.entry(agent).or_default().push(token_hash(&token.id));
                }
                Some(agent) => {
                    let w = format!(
                        "an agent token names agent {agent}, which doesn't exist; not imported"
                    );
                    self.warn(w);
                }
                None => *plain.entry(token.user_id.as_str()).or_default() += 1,
            }
        }
        for (user, count) in plain {
            let email = main
                .users
                .iter()
                .find(|u| u.id == user)
                .map(|u| u.email.clone())
                .unwrap_or_default();
            self.report.skipped.plain_tokens.push(UserTokens {
                user: user.to_owned(),
                email,
                tokens: count,
            });
        }

        let mut out = Vec::new();
        for agent in &main.agents {
            if !self.users.contains(&agent.user_id) {
                let w = format!(
                    "agent {} ({}) belongs to user {}, who doesn't exist; not imported",
                    agent.name, agent.id, agent.user_id
                );
                self.warn(w);
                continue;
            }
            let what = format!("agent {}", agent.name);
            let id = self.parse_id(&what, &agent.id);
            let user = self.parse_id(&what, &agent.user_id);
            let created_at = match parse_iso_ms(&agent.created_at) {
                Some(ms) => ms,
                None => {
                    self.problem(format!(
                        "{what}: createdAt {:?} is not an ISO-8601 instant",
                        agent.created_at
                    ));
                    0
                }
            };
            let revoked = agent.deleted_at.is_some();
            let mut hashes = tokens.remove(agent.id.as_str()).unwrap_or_default();
            if revoked && !hashes.is_empty() {
                self.report.skipped.revoked_agent_tokens += hashes.len();
                hashes.clear();
            }
            hashes.sort();
            out.push((
                AgentRecord {
                    id,
                    user,
                    name: cut(agent.name.trim(), MAX_TITLE_LEN).to_owned(),
                    created_at,
                    revoked,
                },
                hashes,
            ));
        }
        out.sort_by_key(|(a, _)| a.id);
        out
    }

    /// Main-database rows of cut features, and invites.
    fn skipped_main(&mut self) {
        let main = &self.dump.main;
        for invite in &main.space_invites {
            self.report.skipped.invites.push(SkippedInvite {
                space: invite.space_id.clone(),
                email: invite.email.clone(),
                role: role_name(invite.role).to_owned(),
                accepted: invite.accepted_by.is_some(),
                expired: invite.expires_at <= self.opts.now_ms,
            });
        }
        for (table, rows) in &main.raw {
            if !rows.is_empty() {
                self.report
                    .skipped
                    .tables
                    .insert(format!("main.{table}"), rows.len());
            }
        }
        let count = |f: fn(&model::User) -> bool| main.users.iter().filter(|u| f(u)).count();
        self.dropped(
            "users.password (IWillDo has no passwords)",
            count(|u| u.password.is_some()),
        );
        self.dropped("users.googleEmail", count(|u| u.google_email.is_some()));
        self.dropped(
            "users.emailVerifiedAt",
            count(|u| u.email_verified_at.is_some()),
        );
        for user in &self.dump.users {
            for (table, rows) in &user.raw {
                self.raw_table("user", table, rows.len());
            }
        }
    }

    fn dropped(&mut self, what: &str, n: usize) {
        if n > 0 {
            *self
                .report
                .skipped
                .dropped
                .entry(what.to_owned())
                .or_default() += n;
        }
    }

    /// Accounts for a raw (not decoded) table of a user or space database:
    /// the fork's sync bookkeeping and derived data are dropped (IWillDo
    /// rebuilds its own); a table nothing here knows is listed as skipped.
    fn raw_table(&mut self, db: &str, table: &str, rows: usize) {
        if rows == 0 || crate::dump::SPACE_CUT.contains(&table) {
            return;
        }
        let what = match table {
            "changes" | "syncState" => "sync logs and state (IWillDo syncs its own)",
            t if t.starts_with("server_") || t.starts_with("sync_") => {
                "sync logs and state (IWillDo syncs its own)"
            }
            t if t.starts_with("search_") => "derived indexes and counts (recomputed)",
            "project_section_task_stats" | "scheduled_todo_tasks" | "daily_task_counts" => {
                "derived indexes and counts (recomputed)"
            }
            "space_migrations" => "storage migration markers",
            crate::legacy::LEGACY_SECTIONS
            | crate::legacy::LEGACY_DAILY_ENTRIES
            | crate::legacy::LEGACY_STASH_ENTRIES => {
                "rows of legacy tables (already migrated, or replayed by the reader)"
            }
            "attachment_sweep_marks" => "attachment clean-up marks",
            _ => {
                *self
                    .report
                    .skipped
                    .tables
                    .entry(format!("{db}.{table}"))
                    .or_default() += rows;
                return;
            }
        };
        self.dropped(what, rows);
    }

    /// Registry rows whose space file is missing.
    fn registry_without_files(&mut self) {
        let files: BTreeSet<&str> = self
            .dump
            .spaces
            .iter()
            .map(|s| s.space_id.as_str())
            .collect();
        let missing: Vec<String> = self
            .dump
            .main
            .dbs
            .iter()
            .filter(|d| d.kind == model::DbType::Space && d.deleted_at.is_none())
            .filter(|d| !files.contains(d.id.as_str()))
            .map(|d| d.id.clone())
            .collect();
        for id in missing {
            self.warn(format!(
                "space {id} is registered but its file space-{id}.sqlite is missing; nothing to import"
            ));
        }
    }

    // ── spaces ──

    fn space(&mut self, space: &SpaceDb) -> Option<(SpaceInfo, Vec<Change>)> {
        let main = &self.dump.main;
        let registry = main.dbs.iter().find(|d| d.id == space.space_id);
        let name_in = |user: &str| {
            self.dump
                .users
                .iter()
                .find(|u| u.user_id == user)
                .and_then(|u| u.spaces.iter().find(|s| s.id == space.space_id))
                .map(|s| s.name.clone())
        };

        if let Some(deleted_at) = registry.and_then(|r| r.deleted_at) {
            let owner = registry.map(|r| r.user_id.clone()).unwrap_or_default();
            // Deleting removes the space from every member's list.
            let name = name_in(&owner).unwrap_or_else(|| "(name not kept)".to_owned());
            self.report.skipped.deleted_spaces.push(SkippedSpace {
                id: space.space_id.clone(),
                name,
                owner,
                deleted_at,
                tasks: space.tasks.len(),
                trashed: space.trashed.len(),
            });
            return None;
        }

        // The owner: the members table, else the registry, else the user
        // databases (a space never opened by the server since sharing).
        let mut members: Vec<&model::SpaceMember> = main
            .space_members
            .iter()
            .filter(|m| m.space_id == space.space_id)
            .collect();
        members.sort_by(|a, b| (a.created_at, &a.user_id).cmp(&(b.created_at, &b.user_id)));
        let owners: Vec<&str> = members
            .iter()
            .filter(|m| m.role == SpaceRole::Owner)
            .map(|m| m.user_id.as_str())
            .collect();
        let owner: Option<String> = match owners.as_slice() {
            [one] => Some((*one).to_owned()),
            [first, rest @ ..] => {
                let w = format!(
                    "space {}: {} owners in space_members; {first} stays owner, {} become members",
                    space.space_id,
                    owners.len(),
                    rest.join(", ")
                );
                self.warn(w);
                Some((*first).to_owned())
            }
            [] => registry.map(|r| r.user_id.clone()).or_else(|| {
                self.dump
                    .users
                    .iter()
                    .find(|u| {
                        u.spaces.iter().any(|s| {
                            s.id == space.space_id
                                && matches!(s.role, None | Some(SpaceRole::Owner))
                        })
                    })
                    .map(|u| u.user_id.clone())
            }),
        };
        let Some(owner) = owner.filter(|o| self.users.contains(o)) else {
            let w = format!(
                "space {}: no owner can be found (no owner member, no registry row naming an existing user); not imported",
                space.space_id
            );
            self.warn(w);
            return None;
        };
        if registry.is_none() {
            let w = format!(
                "space {}: no registry row (dbs); imported with owner {owner} from the members or user databases",
                space.space_id
            );
            self.warn(w);
        }

        let name = match name_in(&owner) {
            Some(n) if !n.trim().is_empty() => n,
            _ => {
                let fallback = members
                    .iter()
                    .find_map(|m| name_in(&m.user_id))
                    .unwrap_or_else(|| "Shared space".to_owned());
                let w = format!(
                    "space {}: the owner's space list has no name for it; named {fallback:?}",
                    space.space_id
                );
                self.warn(w);
                fallback
            }
        };
        let other_names: BTreeSet<String> = members
            .iter()
            .filter(|m| m.user_id != owner)
            .filter_map(|m| name_in(&m.user_id))
            .filter(|n| *n != name)
            .collect();
        if !other_names.is_empty() {
            let w = format!(
                "space {:?} ({}): members' own lists name it {}; the owner's name is kept",
                name,
                space.space_id,
                other_names
                    .iter()
                    .map(|n| format!("{n:?}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            self.warn(w);
        }

        let sid = self.parse_id("space", &space.space_id);
        let mut info_members = vec![Member {
            user: self.parse_id("space owner", &owner),
            role: Role::Owner,
        }];
        for m in &members {
            if m.user_id == owner {
                continue;
            }
            if !self.users.contains(&m.user_id) {
                let w = format!(
                    "space {}: member {} doesn't exist in users; not imported",
                    space.space_id, m.user_id
                );
                self.warn(w);
                continue;
            }
            *self
                .report
                .converted
                .roles
                .entry(format!("{} → member", role_name(m.role)))
                .or_default() += 1;
            let user = self.parse_id("space member", &m.user_id);
            info_members.push(Member {
                user,
                role: Role::Member,
            });
        }
        let name = cut(name.trim(), MAX_TITLE_LEN).replace(['\n', '\r'], " ");

        if !space.legacy.is_empty() {
            self.report.converted.legacy_migrations.push(format!(
                "space {}: replayed {} ({} sections from categories, {} items re-homed, {} day and {} stash entries from projections, {} entries re-identified)",
                space.space_id,
                space.legacy.migrations.join(", "),
                space.legacy.sections_from_categories,
                space.legacy.items_rehomed,
                space.legacy.daily_entries_from_projections,
                space.legacy.stash_entries_from_projections,
                space.legacy.entries_reidentified,
            ));
        }

        let mut s = SpaceImport::new(self, space, sid);
        s.run();
        let SpaceImport {
            changes,
            stats,
            warnings,
            problems,
            rehomed,
            stale,
            rules,
            overflow,
            ..
        } = s;
        self.report.warnings.extend(warnings);
        self.problems.extend(problems);
        self.report.converted.rehomed.extend(rehomed);
        self.report.skipped.stale_trash.extend(stale);
        self.report.converted.rules.extend(rules);
        self.report.converted.truncated.extend(overflow);
        self.report.imported.add(&stats);
        for (table, rows) in &space.raw {
            self.raw_table("space", table, rows.len());
        }
        self.dropped(
            "member_profiles (names and colours come from the accounts, profile-1)",
            space.member_profiles.len(),
        );
        self.dropped(
            "agent_profiles (agents come from the main database)",
            space.agent_profiles.len(),
        );
        let cut = &space.cut;
        let docs = space
            .tasks
            .iter()
            .filter(|t| t.title_doc.is_some() || t.content_doc.is_some())
            .count()
            + space
                .templates
                .iter()
                .filter(|t| t.title_doc.is_some() || t.content_doc.is_some())
                .count()
            + space
                .checklist_items
                .iter()
                .filter(|c| c.content_doc.is_some())
                .count()
            + cut
                .notes
                .iter()
                .filter(|n| n.title_doc.is_some() || n.content_doc.is_some())
                .count()
            + cut
                .comments
                .iter()
                .filter(|c| c.content_doc.is_some())
                .count()
            + cut
                .mindmap_nodes
                .iter()
                .filter(|n| n.title_doc.is_some() || n.content_doc.is_some())
                .count();
        self.dropped(
            "rows with Yjs documents (titleDoc/contentDoc; their Markdown text is kept)",
            docs,
        );
        self.report.spaces.push(SpaceReport {
            id: space.space_id.clone(),
            name: name.clone(),
            owner: owner.clone(),
            members: info_members.len(),
            changes: changes.len(),
            counts: stats,
        });
        self.imported_spaces
            .push((space.space_id.clone(), name.clone()));
        Some((
            SpaceInfo {
                id: sid,
                name,
                members: info_members,
            },
            changes,
        ))
    }
}

fn role_name(role: SpaceRole) -> &'static str {
    match role {
        SpaceRole::Owner => "owner",
        SpaceRole::Admin => "admin",
        SpaceRole::Editor => "editor",
        SpaceRole::Viewer => "viewer",
    }
}

/// One space's entities → changes.
struct SpaceImport<'a> {
    space: &'a SpaceDb,
    opts: &'a ImportOptions,
    users: &'a BTreeSet<String>,
    sid: Id,
    stamp: Hlc,
    changes: Vec<Change>,
    stats: SpaceCounts,
    warnings: Vec<String>,
    problems: Vec<String>,
    rehomed: Vec<Rehomed>,
    stale: Vec<StaleTrash>,
    rules: Vec<RuleChange>,
    overflow: Vec<Overflow>,
    lists: DailyListIndex,
    list_dates: HashMap<String, Option<LocalDate>>,
    /// Ids of the live entities, by kind.
    folders: BTreeSet<String>,
    projects: BTreeSet<String>,
    inbox_ids: BTreeSet<String>,
    sections: BTreeSet<String>,
    templates: BTreeMap<String, &'a model::TaskTemplate>,
    live_tasks: BTreeSet<String>,
    /// Task ids imported (live and trashed), for checklist parents.
    task_ids: BTreeSet<String>,
}

impl<'a> SpaceImport<'a> {
    fn new(importer: &'a Importer<'a>, space: &'a SpaceDb, sid: Id) -> Self {
        Self {
            space,
            opts: importer.opts,
            users: &importer.users,
            sid,
            stamp: importer.stamp,
            changes: Vec::new(),
            stats: SpaceCounts::default(),
            warnings: Vec::new(),
            problems: Vec::new(),
            rehomed: Vec::new(),
            stale: Vec::new(),
            rules: Vec::new(),
            overflow: Vec::new(),
            lists: DailyListIndex::new(sid),
            list_dates: HashMap::new(),
            folders: space.folders.iter().map(|f| f.id.clone()).collect(),
            projects: space.projects.iter().map(|p| p.id.clone()).collect(),
            inbox_ids: space
                .projects
                .iter()
                .filter(|p| p.is_inbox)
                .map(|p| p.id.clone())
                .collect(),
            sections: space.sections.iter().map(|s| s.id.clone()).collect(),
            templates: space.templates.iter().map(|t| (t.id.clone(), t)).collect(),
            live_tasks: space.tasks.iter().map(|t| t.id.clone()).collect(),
            task_ids: BTreeSet::new(),
        }
    }

    fn sp(&self) -> &str {
        &self.space.space_id
    }

    fn warn(&mut self, w: String) {
        let w = format!("space {}: {w}", self.sp());
        self.warnings.push(w);
    }

    fn problem(&mut self, p: String) {
        let p = format!("space {}: {p}", self.sp());
        self.problems.push(p);
    }

    fn id(&mut self, what: &str, raw: &str) -> Id {
        match raw.parse::<Id>() {
            Ok(id) => id,
            Err(_) => {
                self.problem(format!("{what}: id {raw:?} is not a UUID"));
                Id::NIL
            }
        }
    }

    fn opt_id(&mut self, what: &str, raw: Option<&str>) -> Option<Id> {
        raw.map(|r| self.id(what, r))
    }

    fn push(&mut self, id: Id, field: Field) {
        // Timestamps must be instants in 1900–2199, as sync validates them.
        let instant = match &field {
            Field::Folder(FolderField::CreatedAt(t))
            | Field::Project(ProjectField::CreatedAt(t))
            | Field::Section(SectionField::CreatedAt(t))
            | Field::Task(
                TaskField::CreatedAt(t) | TaskField::ToggledAt(t) | TaskField::TrashedAt(Some(t)),
            )
            | Field::Checklist(ChecklistField::CreatedAt(t) | ChecklistField::CheckedAt(Some(t)))
            | Field::Template(TemplateField::CreatedAt(t)) => Some(*t),
            _ => None,
        };
        if let Some(t) = instant {
            let min = LocalDate::MIN.utc_midnight_ms();
            let max = LocalDate::MAX.utc_midnight_ms() + iwilldo_domain::DAY_MS - 1;
            if !(min..=max).contains(&t) {
                let name = field.key().as_string();
                self.problem(format!(
                    "{id}: {name} {t} ms is not an instant in 1900–2199"
                ));
            }
        }
        self.changes.push(Change {
            id,
            field,
            hlc: self.stamp,
        });
    }

    fn key(&mut self, what: &str, key: &str) -> String {
        if !is_importable_key(key) {
            self.problem(format!(
                "{what}: order key {key:?} is not 1–{MAX_KEY_LEN} base-62 characters"
            ));
        }
        key.to_owned()
    }

    /// One line of at most [`MAX_TITLE_LEN`] bytes; anything cut goes to the
    /// archive.
    fn title(&mut self, id: &str, what: &str, field: &str, s: &str) -> String {
        let mut out = s.to_owned();
        if out.contains(['\n', '\r']) {
            out = out.replace("\r\n", " ").replace(['\n', '\r'], " ");
            self.warn(format!(
                "{what}: {field} had line breaks; joined into one line"
            ));
        }
        self.fit(id, what, field, &out, MAX_TITLE_LEN)
    }

    fn text(&mut self, id: &str, what: &str, field: &str, s: &str) -> String {
        self.fit(id, what, field, s, MAX_TEXT_LEN)
    }

    fn fit(&mut self, id: &str, what: &str, field: &str, s: &str, max: usize) -> String {
        if s.len() <= max {
            return s.to_owned();
        }
        self.warn(format!(
            "{what}: {field} is {} bytes, cut to {max}; the full text is in the archive",
            s.len()
        ));
        self.overflow.push(Overflow {
            space: self.sp().to_owned(),
            id: id.to_owned(),
            field: field.to_owned(),
            text: s.to_owned(),
        });
        cut(s, max).to_owned()
    }

    fn creator(&mut self, what: &str, by: Option<&str>, agent: Option<&str>) -> Creator {
        Creator {
            user: self.opt_id(&format!("{what} creator"), by),
            agent: self.opt_id(&format!("{what} agent"), agent),
        }
    }

    fn assignee(&mut self, what: &str, a: &model::Assignee) -> Assignee {
        match a {
            model::Assignee::Unset => Assignee::Unset,
            model::Assignee::Anyone => Assignee::Anyone,
            model::Assignee::Member(user) => {
                if !self.users.contains(user) {
                    self.warn(format!(
                        "{what}: assignee {user} is not a user; imported as anyone"
                    ));
                    return Assignee::Anyone;
                }
                Assignee::User(self.id(&format!("{what} assignee"), user))
            }
        }
    }

    fn nature(n: Option<model::Nature>) -> Nature {
        match n {
            Some(model::Nature::Red) => Nature::Red,
            Some(model::Nature::Green) => Nature::Green,
            Some(model::Nature::Unknown) | None => Nature::Unknown,
        }
    }

    fn state(s: model::TaskState) -> TaskState {
        match s {
            model::TaskState::Todo => TaskState::Todo,
            model::TaskState::Done => TaskState::Done,
        }
    }

    /// A tree parent (folder or non-inbox project) that exists, or the top
    /// level, where the fork shows a node whose parent is missing.
    fn tree_parent(&mut self, what: &str, parent: Option<&str>) -> Option<Id> {
        let parent = parent?;
        let valid = (self.folders.contains(parent) || self.projects.contains(parent))
            && !self.inbox_ids.contains(parent);
        if !valid {
            self.warn(format!(
                "{what}: parent {parent} is missing or the inbox; imported at the top level, where the fork shows it"
            ));
            return None;
        }
        Some(self.id(&format!("{what} parent"), parent))
    }

    /// A home section that exists, else the inbox's (where the fork restores
    /// a trashed task whose section is gone).
    fn home_section(&mut self, what: &str, section: &str, title: &str, trashed: bool) -> Id {
        if self.sections.contains(section) {
            return self.id(&format!("{what} section"), section);
        }
        let inbox = inbox_section_id(self.sid);
        if !self.sections.contains(&inbox.to_string()) {
            self.problem(format!(
                "{what}: section {section} is gone and the space has no inbox section to put it in"
            ));
        }
        self.rehomed.push(Rehomed {
            space: self.sp().to_owned(),
            id: what_id(what),
            title: title.to_owned(),
            from_section: section.to_owned(),
            trashed,
        });
        if !trashed {
            self.warn(format!(
                "{what}: section {section} doesn't exist; imported into the inbox"
            ));
        }
        inbox
    }

    fn list_date(&mut self, what: &str, list: &str) -> Option<LocalDate> {
        if let Some(d) = self.list_dates.get(list) {
            return *d;
        }
        let from_row = self
            .space
            .daily_lists
            .iter()
            .find(|l| l.id == list)
            .map(|l| l.date.clone());
        let date = match from_row {
            Some(text) => match text.parse::<LocalDate>() {
                Ok(d) => Some(d),
                Err(_) => {
                    self.problem(format!(
                        "{what}: daily list {list} has date {text:?}, not a YYYY-MM-DD in 1900–2199"
                    ));
                    None
                }
            },
            None => {
                let id = self.id(&format!("{what} daily list"), list);
                let d = self.lists.date_of(id);
                match d {
                    Some(d) => self.warn(format!(
                        "{what}: daily list {list} has no row; its id is the list of {d}"
                    )),
                    None => self.warn(format!(
                        "{what}: daily list {list} has no row and is no date's list; imported unscheduled"
                    )),
                }
                d
            }
        };
        self.list_dates.insert(list.to_owned(), date);
        date
    }

    fn day(&mut self, what: &str, entry: Option<&model::DailyEntry>) -> Option<DayPlacement> {
        let entry = entry?;
        let date = self.list_date(what, &entry.daily_list_id)?;
        let key = self.key(&format!("{what} day"), &entry.order_token);
        Some(DayPlacement { date, key })
    }

    fn run(&mut self) {
        let space = self.space;
        // Inbox sanity: the domain finds the inbox by its deterministic id.
        let inbox = inbox_project_id(self.sid).to_string();
        for p in space.projects.iter().filter(|p| p.is_inbox) {
            if p.id != inbox {
                self.warn(format!(
                    "project {} ({}) is marked inbox but isn't the space's inbox id {inbox}",
                    p.title, p.id
                ));
            }
        }
        if !space.projects.iter().any(|p| p.id == inbox) {
            self.warn("the space has no inbox project".into());
        }

        for f in &space.folders {
            let what = format!("folder {} ({})", f.title, f.id);
            let id = self.id(&what, &f.id);
            let title = self.title(&f.id, &what, "title", &f.title);
            let parent = self.tree_parent(&what, f.parent_id.as_deref());
            let key = self.key(&what, &f.order_token);
            self.push(id, Field::Folder(FolderField::Title(title)));
            self.push(id, Field::Folder(FolderField::Parent(parent)));
            self.push(id, Field::Folder(FolderField::Key(key)));
            self.push(id, Field::Folder(FolderField::CreatedAt(f.created_at)));
            self.stats.folders += 1;
        }

        for p in &space.projects {
            let what = format!("project {} ({})", p.title, p.id);
            let id = self.id(&what, &p.id);
            let title = self.title(&p.id, &what, "title", &p.title);
            let icon = self.title(&p.id, &what, "icon", &p.icon);
            let color = match &p.color {
                Some(c) if !is_valid_color(c) => {
                    self.warn(format!(
                        "{what}: colour {c:?} is neither a preset nor #rrggbb; imported without one"
                    ));
                    None
                }
                c => c.clone(),
            };
            let parent = if p.is_inbox {
                None
            } else {
                self.tree_parent(&what, p.parent_id.as_deref())
            };
            let default_assignee = match p.default_assignee.as_deref() {
                Some(u) if !self.users.contains(u) => {
                    self.warn(format!(
                        "{what}: default assignee {u} is not a user; imported without one"
                    ));
                    None
                }
                u => self.opt_id(&format!("{what} default assignee"), u),
            };
            let key = self.key(&what, &p.order_token);
            let creator = self.creator(
                &what,
                p.created_by.as_deref(),
                p.created_by_agent.as_deref(),
            );
            self.push(id, Field::Project(ProjectField::Title(title)));
            self.push(id, Field::Project(ProjectField::Icon(icon)));
            self.push(id, Field::Project(ProjectField::Color(color)));
            self.push(id, Field::Project(ProjectField::Inbox(p.is_inbox)));
            self.push(id, Field::Project(ProjectField::Parent(parent)));
            self.push(
                id,
                Field::Project(ProjectField::DefaultAssignee(default_assignee)),
            );
            self.push(id, Field::Project(ProjectField::Key(key)));
            self.push(id, Field::Project(ProjectField::CreatedAt(p.created_at)));
            self.push(id, Field::Project(ProjectField::CreatedBy(creator)));
            self.stats.projects += 1;
        }

        for s in &space.sections {
            let what = format!("section {} ({})", s.title, s.id);
            let id = self.id(&what, &s.id);
            if !self.projects.contains(&s.project_id) {
                self.warn(format!(
                    "{what}: project {} doesn't exist; imported as is (the fork doesn't show it either)",
                    s.project_id
                ));
            }
            let project = self.id(&format!("{what} project"), &s.project_id);
            let title = self.title(&s.id, &what, "title", &s.title);
            let key = self.key(&what, &s.order_token);
            let creator = self.creator(
                &what,
                s.created_by.as_deref(),
                s.created_by_agent.as_deref(),
            );
            self.push(id, Field::Section(SectionField::Project(project)));
            self.push(id, Field::Section(SectionField::Title(title)));
            self.push(id, Field::Section(SectionField::Key(key)));
            self.push(id, Field::Section(SectionField::CreatedAt(s.created_at)));
            self.push(id, Field::Section(SectionField::CreatedBy(creator)));
            self.stats.sections += 1;
        }

        let templates: Vec<&model::TaskTemplate> = space.templates.iter().collect();
        for t in templates {
            self.template(t);
        }

        // Day and stash entries by task (at most one each in the fork).
        let mut days: BTreeMap<&str, &model::DailyEntry> = BTreeMap::new();
        for e in &space.daily_entries {
            if let Some(prev) = days.insert(e.task_id.as_str(), e) {
                let keep = if prev.created_at > e.created_at {
                    prev
                } else {
                    e
                };
                days.insert(e.task_id.as_str(), keep);
                self.warn(format!(
                    "task {} has two day entries; the later-created one ({}) is kept, as the fork's entry merge does",
                    e.task_id, keep.id
                ));
            }
        }
        let mut stashes: BTreeMap<&str, &model::StashEntry> = BTreeMap::new();
        for e in &space.stash_entries {
            if let Some(prev) = stashes.insert(e.task_id.as_str(), e) {
                let keep = if prev.created_at > e.created_at {
                    prev
                } else {
                    e
                };
                stashes.insert(e.task_id.as_str(), keep);
                self.warn(format!(
                    "task {} has two stash entries; the later-created one ({}) is kept",
                    e.task_id, keep.id
                ));
            }
        }
        for task_id in days.keys().chain(stashes.keys()) {
            if !self.live_tasks.contains(*task_id) {
                self.warn(format!(
                    "a day or stash entry names task {task_id}, which doesn't exist; skipped"
                ));
                self.stats.orphan_entries += 1;
            }
        }

        for t in &space.tasks {
            let day = days.get(t.id.as_str()).copied();
            let stash = stashes.get(t.id.as_str()).map(|e| e.order_token.as_str());
            self.task(t, day, stash, None);
        }

        let mut trashed_checklists = Vec::new();
        for row in &space.trashed {
            let snapshot = match row.snapshot() {
                Ok(s) => s,
                Err(e) => {
                    self.problem(format!(
                        "trash row {}: snapshot doesn't decode: {e}",
                        row.id
                    ));
                    continue;
                }
            };
            let TrashSnapshot::Task(snap) = snapshot else {
                // Trashed notes go to the archive.
                continue;
            };
            if self.live_tasks.contains(&snap.task.id) {
                self.stale.push(StaleTrash {
                    space: self.sp().to_owned(),
                    id: snap.task.id.clone(),
                    title: snap.task.title.clone(),
                    trashed_at: row.trashed_at,
                });
                continue;
            }
            if snap.task.id != row.id {
                self.warn(format!(
                    "trash row {} holds task {}; imported under the task's id",
                    row.id, snap.task.id
                ));
            }
            self.task(
                &snap.task,
                snap.daily_entry.as_ref(),
                snap.stash_entry.as_ref().map(|e| e.order_token.as_str()),
                Some(row.trashed_at),
            );
            trashed_checklists.extend(snap.checklist_items.clone());
        }

        let live_items: BTreeSet<&str> = space
            .checklist_items
            .iter()
            .map(|c| c.id.as_str())
            .collect();
        for c in &space.checklist_items {
            self.checklist(c, false);
        }
        for c in &trashed_checklists {
            if live_items.contains(c.id.as_str()) {
                continue;
            }
            self.checklist(c, true);
        }

        self.instance_tombstones();
    }

    fn template(&mut self, t: &model::TaskTemplate) {
        let what = format!("template {} ({})", t.title, t.id);
        let id = self.id(&what, &t.id);
        let title = self.title(&t.id, &what, "title", &t.title);
        let description = self.text(
            &t.id,
            &what,
            "description",
            t.content.as_deref().unwrap_or(""),
        );
        let rule = normalise_rule(&t.repeat_rule);
        if let Some(reason) = rule.reason {
            self.rules.push(RuleChange {
                space: self.sp().to_owned(),
                template: t.id.clone(),
                title: t.title.clone(),
                from: t.repeat_rule.clone(),
                to: rule.rule.clone(),
                reason: reason.to_owned(),
            });
        }
        let rule_text = self.text(&t.id, &what, "rule", &rule.rule);
        // DTSTART: 0 falls back to createdAt ("legacy templates").
        let dtstart = if t.repeat_rule_dt_start == 0 {
            t.created_at
        } else {
            t.repeat_rule_dt_start
        };
        let start = self.date(&what, "start", dtstart);
        let mut checkpoint = self.date(&what, "checkpoint", t.last_generated_at);
        if rule.sub_daily && self.has_instance_on(&t.id, checkpoint) {
            // The checkpoint's day already has an instance under the fork's
            // sub-daily id, which differs from the daily one: start the daily
            // rule the day after, so the first IWillDo run doesn't add a
            // second instance that day.
            checkpoint = checkpoint.add_days(1);
        }
        let home_section = self.home_section(&what, &t.project_section_id, &t.title, false);
        let key = self.key(&what, &t.order_token);
        let assignee = self.assignee(&what, &t.assignee);
        let creator = self.creator(
            &what,
            t.created_by.as_deref(),
            t.created_by_agent.as_deref(),
        );
        self.push(id, Field::Template(TemplateField::Title(title)));
        self.push(id, Field::Template(TemplateField::Description(description)));
        self.push(id, Field::Template(TemplateField::Rule(rule_text)));
        self.push(id, Field::Template(TemplateField::Start(start)));
        self.push(
            id,
            Field::Template(TemplateField::Home(Home {
                section: home_section,
                key,
            })),
        );
        self.push(
            id,
            Field::Template(TemplateField::Nature(Self::nature(t.nature))),
        );
        self.push(id, Field::Template(TemplateField::Assignee(assignee)));
        self.push(id, Field::Template(TemplateField::Checkpoint(checkpoint)));
        self.push(id, Field::Template(TemplateField::CreatedAt(t.created_at)));
        self.push(id, Field::Template(TemplateField::CreatedBy(creator)));
        self.stats.templates += 1;
    }

    /// Whether a sub-daily template has an instance (live or trashed) whose
    /// occurrence falls on `day` in the import's zone.
    fn has_instance_on(&self, template: &str, day: LocalDate) -> bool {
        let on_day = |t: &model::Task| {
            t.template_id.as_deref() == Some(template)
                && t.template_date
                    .and_then(|ms| self.opts.local_date(ms))
                    .is_some_and(|d| d == day)
        };
        self.space.tasks.iter().any(on_day)
            || self
                .space
                .trashed
                .iter()
                .any(|row| matches!(row.snapshot(), Ok(TrashSnapshot::Task(s)) if on_day(&s.task)))
    }

    fn date(&mut self, what: &str, field: &str, ms: i64) -> LocalDate {
        match self.opts.local_date(ms) {
            Some(d) => d,
            None => {
                self.problem(format!(
                    "{what}: {field} {ms} ms is not an instant in 1900–2199"
                ));
                LocalDate::MIN
            }
        }
    }

    /// The occurrence date of an instance: an abstract UTC day for
    /// daily-or-coarser rules, a real instant (local date) for sub-daily ones
    /// (`docs/fork/recurrence.md` §3).
    fn template_link(&mut self, what: &str, t: &model::Task) -> Option<TemplateLink> {
        let template = t.template_id.as_deref()?;
        let Some(epoch) = t.template_date else {
            self.warn(format!(
                "{what}: names template {template} but no occurrence date; imported as a plain task"
            ));
            return None;
        };
        let sub_daily = self
            .templates
            .get(template)
            .is_some_and(|tpl| normalise_rule(&tpl.repeat_rule).sub_daily);
        let date = if sub_daily {
            self.opts.local_date(epoch)
        } else {
            LocalDate::from_utc_ms(epoch)
        };
        let Some(date) = date else {
            self.problem(format!(
                "{what}: occurrence {epoch} ms is not a date in 1900–2199"
            ));
            return None;
        };
        let template = self.id(&format!("{what} template"), template);
        Some(TemplateLink { template, date })
    }

    fn task(
        &mut self,
        t: &model::Task,
        day: Option<&model::DailyEntry>,
        stash: Option<&str>,
        trashed_at: Option<i64>,
    ) {
        let trashed = trashed_at.is_some();
        let what = format!(
            "{}task {} ({})",
            if trashed { "trashed " } else { "" },
            t.title,
            t.id
        );
        let id = self.id(&what, &t.id);
        let title = self.title(&t.id, &what, "title", &t.title);
        let description = self.text(
            &t.id,
            &what,
            "description",
            t.content.as_deref().unwrap_or(""),
        );
        let section = self.home_section(&what, &t.project_section_id, &t.title, trashed);
        let home_key = self.key(&what, &t.order_token);
        let day = self.day(&what, day);
        let stash = stash.map(|k| self.key(&format!("{what} stash"), k));
        let assignee = self.assignee(&what, &t.assignee);
        let template = self.template_link(&what, t);
        let creator = self.creator(
            &what,
            t.created_by.as_deref(),
            t.created_by_agent.as_deref(),
        );
        let state = Self::state(t.state);

        self.stats.tasks += 1;
        if state == TaskState::Done {
            self.stats.tasks_done += 1;
        }
        if trashed {
            self.stats.tasks_trashed += 1;
        }
        if day.is_some() {
            self.stats.tasks_scheduled += 1;
        }
        if stash.is_some() {
            self.stats.tasks_stashed += 1;
        }
        if template.is_some() {
            self.stats.instances += 1;
        }
        self.task_ids.insert(t.id.clone());

        self.push(id, Field::Task(TaskField::Title(title)));
        self.push(id, Field::Task(TaskField::Description(description)));
        self.push(id, Field::Task(TaskField::State(state)));
        self.push(id, Field::Task(TaskField::Nature(Self::nature(t.nature))));
        self.push(
            id,
            Field::Task(TaskField::Home(Home {
                section,
                key: home_key,
            })),
        );
        self.push(id, Field::Task(TaskField::Day(day)));
        self.push(id, Field::Task(TaskField::Stash(stash)));
        self.push(id, Field::Task(TaskField::Assignee(assignee)));
        self.push(id, Field::Task(TaskField::ToggledAt(t.last_toggled_at)));
        self.push(id, Field::Task(TaskField::Template(template)));
        self.push(id, Field::Task(TaskField::CreatedAt(t.created_at)));
        self.push(id, Field::Task(TaskField::CreatedBy(creator)));
        self.push(id, Field::Task(TaskField::TrashedAt(trashed_at)));
    }

    fn checklist(&mut self, c: &model::ChecklistItem, from_trash: bool) {
        let what = format!("checklist item {} ({})", c.content, c.id);
        let parent_known = match c.parent_type {
            model::ChecklistParent::Task => self.task_ids.contains(&c.parent_id),
            model::ChecklistParent::Template => self.templates.contains_key(&c.parent_id),
        };
        if !parent_known {
            self.warn(format!(
                "{what}: its {} {} doesn't exist; skipped (the fork doesn't show it)",
                match c.parent_type {
                    model::ChecklistParent::Task => "task",
                    model::ChecklistParent::Template => "template",
                },
                c.parent_id
            ));
            self.stats.orphan_checklist_items += 1;
            return;
        }
        let id = self.id(&what, &c.id);
        let parent_id = self.id(&format!("{what} parent"), &c.parent_id);
        let parent = match c.parent_type {
            model::ChecklistParent::Task => ChecklistParent::Task(parent_id),
            model::ChecklistParent::Template => ChecklistParent::Template(parent_id),
        };
        let text = self.title(&c.id, &what, "text", &c.content);
        let key = self.key(&what, &c.order_token);
        let creator = self.creator(
            &what,
            c.created_by.as_deref(),
            c.created_by_agent.as_deref(),
        );
        let done = c.state == model::TaskState::Done;
        self.push(id, Field::Checklist(ChecklistField::Parent(parent)));
        self.push(id, Field::Checklist(ChecklistField::Text(text)));
        self.push(id, Field::Checklist(ChecklistField::Done(done)));
        self.push(
            id,
            Field::Checklist(ChecklistField::CheckedAt(c.checked_at)),
        );
        self.push(id, Field::Checklist(ChecklistField::Key(key)));
        self.push(
            id,
            Field::Checklist(ChecklistField::CreatedAt(c.created_at)),
        );
        self.push(id, Field::Checklist(ChecklistField::CreatedBy(creator)));
        self.stats.checklist_items += 1;
        if from_trash {
            self.stats.checklist_items_trashed += 1;
        }
    }

    /// Recurring instances the fork deleted for good (an instance converted
    /// to a note, or deleted from the trash) inside the window IWillDo's
    /// first generation run scans: a `deleted` tombstone keeps generation
    /// from bringing them back (deviation rec-1; the fork itself would).
    fn instance_tombstones(&mut self) {
        let deleted: BTreeSet<String> = self
            .space
            .raw
            .get("changes")
            .into_iter()
            .flatten()
            .filter(|row| {
                row.data.get("tableName").and_then(Value::as_str) == Some("tasks")
                    && !row.data.get("deletedAt").is_none_or(Value::is_null)
            })
            .filter_map(|row| row.data.get("entityId").and_then(Value::as_str))
            .filter(|id| !self.task_ids.contains(*id))
            .map(str::to_owned)
            .collect();
        if deleted.is_empty() {
            return;
        }
        let Some(today) = self.opts.local_date(self.opts.now_ms) else {
            return;
        };
        let mut found = BTreeSet::new();
        let templates: Vec<(String, i64)> = self
            .space
            .templates
            .iter()
            .map(|t| (t.id.clone(), t.last_generated_at))
            .collect();
        for (template, last_generated) in templates {
            let Ok(tid) = template.parse::<Id>() else {
                continue;
            };
            let checkpoint = self
                .opts
                .local_date(last_generated)
                .unwrap_or(LocalDate::MIN);
            let from = checkpoint.max(today.add_days(-GENERATION_WINDOW_DAYS));
            let mut d = from;
            while d <= today {
                let instance = instance_id(self.sid, tid, d);
                if deleted.contains(&instance.to_string()) {
                    found.insert(instance);
                }
                if d == LocalDate::MAX {
                    break;
                }
                d = d.add_days(1);
            }
        }
        for id in found {
            self.push(id, Field::Task(TaskField::Deleted(true)));
            self.stats.instance_tombstones += 1;
        }
    }
}

/// The id at the end of a `"<kind> <title> (<id>)"` description.
fn what_id(what: &str) -> String {
    what.rsplit_once('(')
        .map(|(_, rest)| rest.trim_end_matches(')').to_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        let n = normalise_rule("RRULE:FREQ=DAILY;INTERVAL=1");
        assert_eq!(
            (n.rule.as_str(), n.reason, n.sub_daily),
            ("RRULE:FREQ=DAILY;INTERVAL=1", None, false)
        );
        let n = normalise_rule("FREQ=HOURLY;INTERVAL=2");
        assert_eq!(n.rule, "FREQ=DAILY;INTERVAL=1");
        assert!(n.sub_daily && n.reason.is_some());
        let n = normalise_rule("INTERVAL=3");
        assert_eq!(n.rule, "FREQ=DAILY;INTERVAL=1");
        assert!(n.sub_daily);
        let n = normalise_rule("FREQ=DAILY;INTERVAL=1;BYHOUR=9;BYMINUTE=30");
        assert_eq!(n.rule, "FREQ=DAILY;INTERVAL=1");
        assert!(!n.sub_daily && n.reason.is_some());
        let n = normalise_rule("RRULE:FREQ=weekly;BYSECOND=0;BYDAY=MO");
        assert_eq!(n.rule, "RRULE:FREQ=weekly;BYDAY=MO");
        let n = normalise_rule("DTSTART:20260101T000000Z\nRRULE:FREQ=MONTHLY");
        assert_eq!(n.rule, "RRULE:FREQ=MONTHLY");
        assert!(n.reason.is_some() && !n.sub_daily);
        // Shapes rrule.js expanded loosely and IWillDo rejects (rec-4b).
        for loose in ["FREQ=WEEKLY;BYMONTHDAY=5", "FREQ=DAILY;INTERVAL=0"] {
            let n = normalise_rule(loose);
            assert_eq!(n.rule, "FREQ=DAILY;INTERVAL=1", "{loose}");
            assert!(n.reason.unwrap().contains("rec-4b"), "{loose}");
            assert!(!n.sub_daily, "{loose}");
        }
        // Every result is a rule the domain expands.
        for rule in [
            "RRULE:FREQ=DAILY;INTERVAL=1",
            "FREQ=HOURLY;INTERVAL=2",
            "INTERVAL=3",
            "FREQ=DAILY;INTERVAL=1;BYHOUR=9;BYMINUTE=30",
            "FREQ=WEEKLY;INTERVAL=1;BYDAY=MO,WE,FR;UNTIL=20281231T000000Z",
            "FREQ=MONTHLY;INTERVAL=1;BYMONTHDAY=1;COUNT=24",
            "FREQ=YEARLY;INTERVAL=1;BYMONTH=3;BYMONTHDAY=5",
            "nonsense",
        ] {
            let n = normalise_rule(rule);
            assert!(
                iwilldo_domain::recurrence::validate_rule(&n.rule).is_ok(),
                "{rule} → {}",
                n.rule
            );
        }
    }

    #[test]
    fn keys_and_colours() {
        assert!(is_importable_key("a0"));
        assert!(is_importable_key("Zx4ea"));
        assert!(!is_importable_key(""));
        assert!(!is_importable_key("a 0"));
        assert!(!is_importable_key(&"a".repeat(MAX_KEY_LEN + 1)));
        assert!(is_valid_color("teal") && is_valid_color("#1A2b3c"));
        assert!(!is_valid_color("navy") && !is_valid_color("#12345"));
    }

    #[test]
    fn dates_in_a_zone() {
        let utc = ImportOptions {
            now_ms: 0,
            node: 1,
            tz: chrono_tz::UTC,
        };
        let jerusalem = ImportOptions {
            tz: chrono_tz::Asia::Jerusalem,
            ..utc.clone()
        };
        // 2026-12-20 22:30 UTC is already the 21st in Jerusalem (UTC+2).
        let ms = 1_797_724_800_000 + 81_000_000;
        assert_eq!(utc.local_date(ms).unwrap().to_string(), "2026-12-20");
        assert_eq!(jerusalem.local_date(ms).unwrap().to_string(), "2026-12-21");
        assert_eq!(
            parse_iso_ms("2026-12-20T17:50:29.220Z"),
            Some(1_797_789_029_220)
        );
    }

    #[test]
    fn token_hashes_are_sha256() {
        assert_eq!(
            token_hash("abc")
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
