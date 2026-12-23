//! Where things were last painted: every list, row, checkbox, button and
//! text field, recorded with `canvas` prepaint callbacks (debug selectors
//! don't exist in release builds, which T1 runs). Drops are computed from
//! it, and the tests and the headless tools (`--ready-file`) find what to
//! click in it.

use std::{cell::RefCell, fmt::Write as _, rc::Rc};

use gpui::{Bounds, IntoElement, ParentElement, Pixels, Point, Styled, canvas, div};
use iwilldo_core::event::{DropAt, Edge, ItemRef, ListRef, RowRef};

/// Which pane a list is painted in: the left side (the tree, the selected
/// source's lists, the stash column), the plan, the detail, an overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pane {
    Sources,
    Plan,
    Detail,
    Overlay,
}

impl Pane {
    pub fn name(self) -> &'static str {
        match self {
            Pane::Sources => "sources",
            Pane::Plan => "plan",
            Pane::Detail => "detail",
            Pane::Overlay => "overlay",
        }
    }
}

/// One painted row.
#[derive(Clone, Debug)]
pub struct RowBox {
    pub row: RowRef,
    pub title: String,
    pub bounds: Bounds<Pixels>,
    /// Its done checkbox.
    pub toggle: Option<Bounds<Pixels>>,
    /// A tree entry's expand/collapse chevron.
    pub chevron: Option<Bounds<Pixels>>,
    /// The core focused this copy of the row.
    pub focused: bool,
    /// Where the task being placed goes (a tree entry).
    pub target: bool,
}

/// One painted list (a source list, a plan day, the source entries, the
/// detail's checklist, search results): its header and rows, the drop
/// target of its pane.
#[derive(Clone, Debug)]
pub struct ListBox {
    pub pane: Pane,
    pub list: ListRef,
    /// The whole list, header included.
    pub bounds: Bounds<Pixels>,
    pub rows: Vec<RowBox>,
    /// Whether a drop on its header or container is accepted (the core's
    /// `ListVm.accepts_drops`); rows always are drop targets.
    pub accepts_drops: bool,
    /// The scroll containers it is painted in, innermost first
    /// (`MainView`'s scroll handles).
    pub scrolls: Vec<String>,
    /// Where its rows show when they scroll under its header; rows outside
    /// are painted but out of sight.
    pub clip: Option<Bounds<Pixels>>,
    /// The rows a month cell has no room for (its "+N more").
    pub hidden: usize,
    /// The ghost of the task being placed, in the list it goes to.
    pub ghost: Option<Bounds<Pixels>>,
}

/// A painted control, by name (`button <name>`, `input <name>`).
#[derive(Clone, Debug)]
pub struct Control {
    pub name: String,
    pub bounds: Bounds<Pixels>,
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub lists: Vec<ListBox>,
    pub buttons: Vec<Control>,
    pub inputs: Vec<Control>,
}

/// The layout a window's elements fill in as they are painted.
pub type Painted = Rc<RefCell<Layout>>;

/// `child`, with its painted bounds recorded under `name` (for the tests
/// and the headless tools).
pub fn tracked(
    painted: &Painted,
    input: bool,
    name: impl Into<String>,
    child: impl IntoElement,
) -> gpui::Div {
    fn controls(layout: &mut Layout, input: bool) -> &mut Vec<Control> {
        if input {
            &mut layout.inputs
        } else {
            &mut layout.buttons
        }
    }
    let slot = {
        let mut layout = painted.borrow_mut();
        let list = controls(&mut layout, input);
        list.push(Control {
            name: name.into(),
            bounds: Bounds::default(),
        });
        list.len() - 1
    };
    let painted = Rc::clone(painted);
    div().relative().child(child).child(
        canvas(
            move |bounds, _, _| {
                if let Some(c) = controls(&mut painted.borrow_mut(), input).get_mut(slot) {
                    c.bounds = bounds;
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full(),
    )
}

pub fn list_key(list: &ListRef) -> String {
    match list {
        ListRef::Section { id } => format!("section:{id}"),
        ListRef::Day { date } => format!("day:{date}"),
        ListRef::Stash => "stash".into(),
        ListRef::Overdue => "overdue".into(),
        ListRef::Search => "search".into(),
        ListRef::Trash => "trash".into(),
        ListRef::Tree => "tree".into(),
        ListRef::Checklist { parent } => format!("checklist:{parent}"),
    }
}

/// What a row is, unique in its list: the row's element id. gpui finds the
/// row a press began on by its id, so the id must stay with the task. Were
/// it the row's place in the list, a sync that moves rows between a press
/// and the first move would hand the press to another task, and that one
/// would be dragged (or none, when the list got shorter).
pub fn item_key(item: &ItemRef) -> String {
    match item {
        ItemRef::Task { id } => format!("task:{id}"),
        ItemRef::Template { id } => format!("template:{id}"),
        ItemRef::Upcoming { template, date } => format!("upcoming:{template}:{date}"),
        ItemRef::ChecklistItem { id } => format!("item:{id}"),
        ItemRef::Folder { id } => format!("folder:{id}"),
        ItemRef::Project { id } => format!("project:{id}"),
        ItemRef::Placeholder => "placeholder".into(),
    }
}

fn b(bounds: &Bounds<Pixels>) -> String {
    format!(
        "{} {} {} {}",
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height)
    )
}

impl Layout {
    /// One line per element, window coordinates in logical pixels, the
    /// bounds last: `input <name> x y w h`, `button <name> x y w h`, `list
    /// <pane> <list> x y w h`, `row <pane> <title> x y w h`, `toggle <pane>
    /// <title> x y w h`, `chevron <pane> <title> x y w h`. A list whose rows
    /// scroll has a `shows <pane> <list> x y w h` after it: a row outside
    /// those bounds is out of sight, and what is there takes the pointer.
    pub fn describe(&self) -> String {
        let mut out = String::new();
        for input in &self.inputs {
            let _ = writeln!(out, "input {} {}", input.name, b(&input.bounds));
        }
        for button in &self.buttons {
            let _ = writeln!(out, "button {} {}", button.name, b(&button.bounds));
        }
        for list in &self.lists {
            let pane = list.pane.name();
            let _ = writeln!(
                out,
                "list {pane} {} {}",
                list_key(&list.list),
                b(&list.bounds)
            );
            if let Some(clip) = &list.clip {
                let _ = writeln!(out, "shows {pane} {} {}", list_key(&list.list), b(clip));
            }
            for row in &list.rows {
                let _ = writeln!(out, "row {pane} {} {}", row.title, b(&row.bounds));
                if let Some(toggle) = &row.toggle {
                    let _ = writeln!(out, "toggle {pane} {} {}", row.title, b(toggle));
                }
                if let Some(chevron) = &row.chevron {
                    let _ = writeln!(out, "chevron {pane} {} {}", row.title, b(chevron));
                }
            }
        }
        out
    }

    /// Whether `at` is on one of list `index`'s rows that show there.
    pub fn on_row(&self, index: usize, at: Point<Pixels>) -> bool {
        self.lists.get(index).is_some_and(|list| {
            list.clip.is_none_or(|clip| clip.contains(&at))
                && list.rows.iter().any(|r| r.bounds.contains(&at))
        })
    }

    /// Where a drop at `at` over list `index` lands: on the row under the
    /// pointer (`Top` above its middle, `Bottom` below), else at the list's
    /// start (its header and above its rows) or end.
    pub fn drop_at(&self, index: usize, at: Point<Pixels>) -> Option<DropAt> {
        let list = self.lists.get(index)?;
        let shows = |y: Pixels| {
            list.clip
                .is_none_or(|clip| clip.top() <= y && y < clip.bottom())
        };
        if let Some(row) = list
            .rows
            .iter()
            .filter(|_| shows(at.y))
            .find(|r| r.bounds.top() <= at.y && at.y < r.bounds.bottom())
        {
            let edge = if at.y < row.bounds.center().y {
                Edge::Top
            } else {
                Edge::Bottom
            };
            return Some(DropAt::Row {
                row: row.row.clone(),
                edge,
            });
        }
        let above = list.rows.first().is_none_or(|r| at.y < r.bounds.top())
            || list.clip.is_some_and(|clip| at.y < clip.top());
        Some(DropAt::List {
            list: list.list.clone(),
            edge: if above { Edge::Top } else { Edge::Bottom },
        })
    }

    /// The painted row titled `title` in `pane`.
    pub fn row(&self, pane: Pane, title: &str) -> Option<&RowBox> {
        self.lists
            .iter()
            .filter(|l| l.pane == pane)
            .flat_map(|l| &l.rows)
            .find(|r| r.title == title)
    }

    /// The painted list `list` in `pane`.
    pub fn list(&self, pane: Pane, list: &ListRef) -> Option<&ListBox> {
        self.lists
            .iter()
            .find(|l| l.pane == pane && &l.list == list)
    }

    /// The painted button `name`.
    pub fn button(&self, name: &str) -> Option<Bounds<Pixels>> {
        self.buttons
            .iter()
            .find(|c| c.name == name)
            .map(|c| c.bounds)
    }

    /// The painted text field `name`.
    pub fn input(&self, name: &str) -> Option<Bounds<Pixels>> {
        self.inputs
            .iter()
            .find(|c| c.name == name)
            .map(|c| c.bounds)
    }
}
