//! The text outlines of the MCP tools (`docs/mcp.md` §Output grammar; the
//! fork's `apps/api/src/mcp/views.ts`), rendered from a space's
//! [`SpaceData`]. Lists come from the domain queries where the domain has
//! them, so Claude Code sees what the apps show; the agenda's overdue and day
//! lists follow the fork's own MCP orderings (overdue by date then id; a day
//! with done tasks interleaved by position).
//!
//! Every line that names an object ends its title with ` (<id>)`; parts are
//! joined with ` · `; outputs have no trailing newline. Trashed tasks are
//! invisible here, as deleted rows are in the fork.

use iwilldo_domain::query::{self, SectionItem, TreeKind};
use iwilldo_domain::search::SearchIndex;
use iwilldo_domain::{
    AgentId, Assignee, ChecklistParent, Creator, Id, LocalDate, Nature, SpaceData, Task, TaskState,
    Template, UserId,
};

use super::text::{js_trim, one_line, weekday_short};

/// `get_project` shows at most this many rows across sections.
pub const PROJECT_VIEW_ITEM_LIMIT: usize = 500;
/// `get_agenda` shows at most this many overdue and stash tasks.
pub const AGENDA_LIST_LIMIT: usize = 100;

/// Who is asking: what they made carries no creator marker, and a task
/// assigned to them reads `for you`.
#[derive(Clone, Copy, Debug)]
pub struct Viewer {
    pub user: UserId,
    pub agent: Option<AgentId>,
}

/// A space as one caller sees it.
pub struct View<'a> {
    space: &'a SpaceData,
    viewer: Viewer,
}

/// A failed read (`Project not found`, `Section not found`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotFound(pub &'static str);

impl<'a> View<'a> {
    pub fn new(space: &'a SpaceData, viewer: Viewer) -> View<'a> {
        View { space, viewer }
    }

    /// A task that exists and is not in the trash.
    pub fn live_task(&self, id: Id) -> Option<&'a Task> {
        self.space
            .tasks
            .get(&id)
            .filter(|task| task.trashed_at.is_none())
    }

    fn email(&self, user: UserId) -> Option<&'a str> {
        self.space
            .profiles
            .iter()
            .find(|p| p.user == user)
            .map(|p| p.email.as_str())
    }

    fn agent_name(&self, agent: AgentId) -> Option<&'a str> {
        self.space
            .agents
            .iter()
            .find(|a| a.agent == agent)
            .map(|a| a.name.as_str())
    }

    /// `by <email>` unless the caller made it; `via <agent>` unless the
    /// calling agent did.
    fn creator_parts(&self, creator: &Creator) -> Vec<String> {
        let mut parts = Vec::new();
        if let Some(user) = creator.user
            && user != self.viewer.user
        {
            parts.push(format!(
                "by {}",
                self.email(user).unwrap_or("another member")
            ));
        }
        if let Some(agent) = creator.agent
            && Some(agent) != self.viewer.agent
        {
            parts.push(format!(
                "via {}",
                self.agent_name(agent).unwrap_or("an AI assistant")
            ));
        }
        parts
    }

    fn with_creator(&self, line: String, creator: &Creator) -> String {
        let mut parts = vec![line];
        parts.extend(self.creator_parts(creator));
        parts.join(" · ")
    }

    /// `<project> / <section>`, or `<project>` when both titles are equal;
    /// `None` when the section doesn't exist.
    fn location(&self, section: Id) -> Option<String> {
        let section = self.space.sections.get(&section)?;
        let project = self
            .space
            .projects
            .get(&section.project)
            .map_or("?", |p| p.title.as_str());
        Some(if project == section.title {
            project.to_owned()
        } else {
            format!("{project} / {}", section.title)
        })
    }

    fn checklist_counts(&self, parent: ChecklistParent) -> Option<(usize, usize)> {
        let mut total = 0;
        let mut done = 0;
        for item in self.space.checklist.values() {
            if item.parent == parent {
                total += 1;
                done += usize::from(item.done);
            }
        }
        (total > 0).then_some((done, total))
    }

    /// One task line (`docs/fork/mcp.md` §6.3, without time and duration).
    pub fn task_line(&self, task: &Task, with_location: bool) -> String {
        let mark = if task.state == TaskState::Done {
            "x"
        } else {
            " "
        };
        let mut parts = vec![format!(
            "- [{mark}] {} ({})",
            one_line(&task.title),
            task.id
        )];
        if let Some(day) = &task.day {
            parts.push(day.date.to_string());
        }
        if task.stash.is_some() {
            parts.push("stash".to_owned());
        }
        match task.nature {
            Nature::Red => parts.push("red".to_owned()),
            Nature::Green => parts.push("green".to_owned()),
            Nature::Unknown => {}
        }
        if let Assignee::User(user) = task.assignee {
            parts.push(if user == self.viewer.user {
                "for you".to_owned()
            } else {
                format!("for {}", self.email(user).unwrap_or("another member"))
            });
        }
        if let Some((done, total)) = self.checklist_counts(ChecklistParent::Task(task.id)) {
            parts.push(format!("checklist {done}/{total}"));
        }
        if with_location && let Some(location) = self.location(task.home.section) {
            parts.push(format!("in {location}"));
        }
        parts.extend(self.creator_parts(&task.created_by));
        parts.join(" · ")
    }

    fn template_line(&self, template: &Template) -> String {
        self.with_creator(
            format!(
                "- template: {} ({}) · repeats {}",
                one_line(&template.title),
                template.id,
                template.rule
            ),
            &template.created_by,
        )
    }

    /// The fork's `renderTasks`: the tasks that exist, in the given order
    /// (repeats repeat), with locations.
    pub fn tasks(&self, ids: &[Id]) -> String {
        ids.iter()
            .filter_map(|id| self.live_task(*id))
            .map(|task| self.task_line(task, true))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn section_todo(&self, section: Id) -> usize {
        self.space
            .tasks
            .values()
            .filter(|t| {
                t.trashed_at.is_none() && t.state == TaskState::Todo && t.home.section == section
            })
            .count()
    }

    fn push_project(&self, lines: &mut Vec<String>, project: Id, indent: &str) {
        let Some(p) = self.space.projects.get(&project) else {
            return;
        };
        let sections = query::project_sections(self.space, project);
        let counts: Vec<usize> = sections.iter().map(|s| self.section_todo(*s)).collect();
        lines.push(format!(
            "{indent}- {} ({}){} · {} todo",
            p.title,
            p.id,
            if p.inbox { " [inbox]" } else { "" },
            counts.iter().sum::<usize>()
        ));
        for (section, todo) in sections.iter().zip(counts) {
            let title = self
                .space
                .sections
                .get(section)
                .map_or("", |s| s.title.as_str());
            lines.push(format!("{indent}  - section: {title} ({section}) · {todo}"));
        }
    }

    /// `list_projects`: the inbox, then the sidebar tree depth-first.
    pub fn projects(&self) -> String {
        let mut lines = vec!["Folders and projects (todo counts):".to_owned()];
        let mut inboxes: Vec<_> = self.space.projects.values().filter(|p| p.inbox).collect();
        inboxes.sort_by(|a, b| (&a.key, a.id).cmp(&(&b.key, b.id)));
        for inbox in inboxes {
            self.push_project(&mut lines, inbox.id, "");
        }
        for node in query::tree(self.space) {
            let indent = "  ".repeat(node.depth as usize);
            match node.kind {
                TreeKind::Project => self.push_project(&mut lines, node.id, &indent),
                TreeKind::Folder => {
                    let title = self
                        .space
                        .folders
                        .get(&node.id)
                        .map_or("", |f| f.title.as_str());
                    lines.push(format!("{indent}- folder: {title} ({})", node.id));
                }
            }
        }
        lines.join("\n")
    }

    /// `get_project`, optionally one section from `offset` on.
    pub fn project(&self, project: &str, page: Option<(&str, usize)>) -> Result<String, NotFound> {
        let project = project
            .parse::<Id>()
            .ok()
            .and_then(|id| self.space.projects.get(&id))
            .ok_or(NotFound("Project not found"))?;
        let sections: Vec<Id> = query::project_sections(self.space, project.id)
            .into_iter()
            .filter(|s| page.is_none_or(|(want, _)| s.to_string() == want))
            .collect();
        if page.is_some() && sections.is_empty() {
            return Err(NotFound("Section not found"));
        }
        let mut lines = vec![format!(
            "# {} ({}){}",
            project.title,
            project.id,
            if project.inbox { " [inbox]" } else { "" }
        )];
        let mut budget = PROJECT_VIEW_ITEM_LIMIT;
        let start = page.map_or(0, |(_, offset)| offset);
        for section in sections {
            let rows: Vec<String> = query::section_items(self.space, section)
                .todo
                .into_iter()
                .filter_map(|item| match item {
                    SectionItem::Task(id) => self.live_task(id).map(|t| self.task_line(t, false)),
                    SectionItem::Template(id) => {
                        self.space.templates.get(&id).map(|t| self.template_line(t))
                    }
                })
                .collect();
            let title = self
                .space
                .sections
                .get(&section)
                .map_or("", |s| s.title.as_str());
            lines.push(format!("## {title} ({section}) · {} items", rows.len()));
            let shown: Vec<String> = rows.iter().skip(start).take(budget).cloned().collect();
            budget -= shown.len();
            let hidden = rows.len().saturating_sub(start + shown.len());
            let next = start + shown.len();
            lines.extend(shown);
            if hidden > 0 {
                lines.push(format!(
                    "- …{hidden} more (get_project with sectionId {section} and offset {next})"
                ));
            }
        }
        Ok(lines.join("\n"))
    }

    /// `get_agenda` over `from..=to` (the caller checked the span).
    pub fn agenda(
        &self,
        from: LocalDate,
        to: LocalDate,
        include_overdue: bool,
        include_stash: bool,
        include_done: bool,
    ) -> String {
        let mut lines = Vec::new();
        if include_overdue {
            let mut overdue: Vec<(&Task, LocalDate)> = self
                .space
                .tasks
                .values()
                .filter(|t| t.trashed_at.is_none() && t.state == TaskState::Todo)
                .filter_map(|t| t.day.as_ref().map(|d| (t, d.date)))
                .filter(|(_, date)| *date < from)
                .collect();
            overdue.sort_by_key(|(t, date)| (*date, t.id));
            lines.push(format!("## Overdue (scheduled before {from})"));
            for (task, _) in overdue.iter().take(AGENDA_LIST_LIMIT) {
                lines.push(self.task_line(task, true));
            }
            if overdue.len() > AGENDA_LIST_LIMIT {
                lines.push(
                    "- …more overdue tasks (call again with a later `from` or reschedule these to see the rest)"
                        .to_owned(),
                );
            }
            if overdue.is_empty() {
                lines.push("- none".to_owned());
            }
        }
        let mut day = from;
        loop {
            let mut tasks: Vec<&Task> = self
                .space
                .tasks
                .values()
                .filter(|t| t.trashed_at.is_none())
                .filter(|t| include_done || t.state == TaskState::Todo)
                .filter(|t| t.day.as_ref().is_some_and(|d| d.date == day))
                .collect();
            tasks.sort_by(|a, b| {
                let key = |t: &Task| t.day.as_ref().map(|d| d.key.clone());
                (key(a), a.id).cmp(&(key(b), b.id))
            });
            lines.push(format!(
                "## {day} {}{}",
                weekday_short(day),
                if tasks.is_empty() { " · free" } else { "" }
            ));
            lines.extend(tasks.iter().map(|t| self.task_line(t, true)));
            if day >= to {
                break;
            }
            day = day.add_days(1);
        }
        if include_stash {
            let stash: Vec<&Task> = query::stash_list(self.space)
                .todo
                .into_iter()
                .filter_map(|id| self.live_task(id))
                .collect();
            lines.push("## Stash".to_owned());
            for task in stash.iter().take(AGENDA_LIST_LIMIT) {
                lines.push(self.task_line(task, true));
            }
            if stash.len() > AGENDA_LIST_LIMIT {
                lines.push(format!(
                    "- …more stash tasks after the first {AGENDA_LIST_LIMIT} (use search to find one)"
                ));
            }
            if stash.is_empty() {
                lines.push("- none".to_owned());
            }
        }
        lines.join("\n")
    }

    /// `search` in the space's `index`: the hits in rank order; a full page
    /// says there may be more.
    pub fn search(&self, index: &SearchIndex, query: &str, limit: usize) -> String {
        let hits: Vec<&Task> = index
            .search(self.space, query, limit)
            .into_iter()
            .filter_map(|id| self.live_task(id))
            .collect();
        if hits.is_empty() {
            return "No matches.".to_owned();
        }
        let mut lines: Vec<String> = hits.iter().map(|t| self.task_line(t, true)).collect();
        if hits.len() >= limit {
            lines.push(
                "- …there may be more matches (raise limit, at most 50, or narrow the query)"
                    .to_owned(),
            );
        }
        lines.join("\n")
    }

    fn checklist_lines(&self, parent: ChecklistParent) -> Vec<String> {
        let items = query::checklist(self.space, parent);
        if items.is_empty() {
            return Vec::new();
        }
        let mut lines = vec!["checklist:".to_owned()];
        for id in items {
            if let Some(item) = self.space.checklist.get(&id) {
                let mark = if item.done { "x" } else { " " };
                lines.push(format!("- [{mark}] {} ({})", one_line(&item.text), item.id));
            }
        }
        lines
    }

    fn content_lines(text: &str) -> Vec<String> {
        let text = js_trim(text);
        if text.is_empty() {
            Vec::new()
        } else {
            vec!["content:".to_owned(), text.to_owned()]
        }
    }

    /// `get_items`: one block per requested id, in request order.
    pub fn items(&self, ids: &[String]) -> String {
        ids.iter()
            .map(|raw| {
                let id = raw.parse::<Id>().ok();
                if let Some(task) = id.and_then(|id| self.live_task(id)) {
                    let mut lines = vec!["### Task".to_owned(), self.task_line(task, true)];
                    lines.extend(Self::content_lines(&task.description));
                    lines.extend(self.checklist_lines(ChecklistParent::Task(task.id)));
                    lines.join("\n")
                } else if let Some(template) = id.and_then(|id| self.space.templates.get(&id)) {
                    let mut lines = vec![
                        format!(
                            "### Recurring template: {} ({})",
                            one_line(&template.title),
                            template.id
                        ),
                        self.with_creator(
                            format!(
                                "repeats {} · in {}",
                                template.rule,
                                self.location(template.home.section)
                                    .unwrap_or_else(|| "?".to_owned())
                            ),
                            &template.created_by,
                        ),
                    ];
                    lines.extend(Self::content_lines(&template.description));
                    lines.extend(self.checklist_lines(ChecklistParent::Template(template.id)));
                    lines.join("\n")
                } else {
                    format!("### Not found: {raw}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}
