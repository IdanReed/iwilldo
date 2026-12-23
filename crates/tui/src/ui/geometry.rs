//! Where the panes go: the tree, the selected source's lists, the stash
//! column, the dividers, the plan and the detail pane, as rectangles
//! (`docs/layout.md`). Drawing and the mouse both ask here, so a drag lands
//! where the divider is drawn. The core decides the split's direction and
//! share, the flows and the sizes the user dragged; the minimum sizes on top
//! of them are this shell's.

use iwilldo_core::{
    ViewModel,
    event::{Flow, PaneId, PlanMode, Source, SplitDirection},
};
use ratatui::layout::{Position, Rect};

use super::{LeftColumn, Pane, focused_left, focused_pane};
use crate::app::{App, Divider, Slot};

/// The left columns' smallest widths; one that doesn't get it is left out.
const TREE_MIN: u16 = 16;
const LIST_MIN: u16 = 22;
const STASH_MIN: u16 = 20;
/// The tree's width when neither the config nor the user sizes it, where the
/// default share of the window (picked for the GUI) comes to less: a project's
/// name still reads. The others' room goes first.
const TREE_DEFAULT: u16 = 24;
/// The tree shrinks (to its minimum) until the lists and the stash get
/// these.
const LIST_WANTS: u16 = 40;
const STASH_WANTS: u16 = 30;
/// Short of that, the tree still gets this, where project names mostly read
/// whole, as long as the lists keep `LIST_READS` (and no stash is beside them). An open detail pane and
/// the plan make room for both, down to their own minimums.
const TREE_READS: u16 = 22;
const LIST_READS: u16 = 28;
/// The detail pane shrinks to this before the split loses room.
const DETAIL_MIN: u16 = 32;
/// The smallest halves of a stacked split.
const LEFT_MIN_HEIGHT: u16 = 6;
const PLAN_MIN_HEIGHT: u16 = 8;
/// A section's column.
const COLUMN_MIN: u16 = 20;
/// The next section's column shows its first cells from this much room on.
const PEEK_MIN: u16 = 6;
/// A day's column in a row of days: room for a word or two beside the
/// marks. A row with less for each shows fewer days and scrolls sideways.
pub const DAY_ACROSS_MIN: u16 = 14;
/// Beside the left side, unless a little narrower shows the whole week: the
/// divider gives the plan more. A narrow terminal has no more to give.
pub const DAY_ACROSS_FIT: u16 = 10;
/// The narrowest a column of days (or the overdue group's) gets before the
/// plan shows fewer of them (the ones around the focus).
pub const DAY_COLUMN_MIN: u16 = 18;
/// A narrow terminal shows the detail under the focused pane from this
/// height.
const DETAIL_BELOW: u16 = 24;

/// The shares the core accepts (`docs/layout.md`, "The split").
pub const SHARES: std::ops::RangeInclusive<u32> = 15..=85;
/// The pane sizes it accepts, in thousandths of the window's width
/// (`docs/layout.md`, "Pane sizes").
pub const SIZES: std::ops::RangeInclusive<u32> = 50..=600;

/// The panes of one frame; `None`: not shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Panes {
    pub tree: Option<Rect>,
    pub lists: Option<Rect>,
    pub stash: Option<Rect>,
    pub plan: Option<Rect>,
    pub detail: Option<Rect>,
    pub split: Option<Split>,
    /// The section columns in `lists`, when the lists run across.
    pub sections: Vec<SectionColumn>,
    /// The other dividers that drag.
    pub edges: Vec<Edge>,
    /// The one-cell lines that don't.
    pub rules: Vec<Rect>,
}

impl Panes {
    /// The divider a press at `at` grabs.
    pub fn divider(&self, at: Position) -> Option<Divider> {
        if self.split.is_some_and(|s| s.grabs(at)) {
            return Some(Divider::Plan);
        }
        let edge = self.edges.iter().find(|e| e.grabs(at))?;
        Some(Divider::Pane(edge.pane, edge.nth))
    }

    /// What `divider` sizes, with the divider at `at` (`None`: where it is
    /// drawn).
    pub fn size_at(&self, divider: Divider, at: Option<Position>) -> Option<u32> {
        match divider {
            Divider::Plan => {
                let split = self.split?;
                Some(split.share_at(at.unwrap_or(split.divider.as_position())))
            }
            Divider::Pane(pane, nth) => {
                let edge = self.edges.iter().find(|e| e.pane == pane && e.nth == nth)?;
                Some(at.map_or_else(|| edge.size(), |at| edge.size_at(at)))
            }
        }
    }
}

/// One section's column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectionColumn {
    /// Its list's place among the source's.
    pub index: usize,
    /// What shows of it.
    pub area: Rect,
    /// Its whole width: the last one can be cut off at the pane's edge.
    pub width: u16,
}

impl SectionColumn {
    pub fn whole(&self) -> bool {
        self.area.width == self.width
    }
}

/// A divider that sizes a pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub pane: PaneId,
    /// For the section columns, how many stand between it and the pane's
    /// left side (they share one width); 1 for the others.
    pub nth: u16,
    pub line: Rect,
    /// The pane's (or a column's) width as drawn.
    width: u16,
    /// The window's.
    window: u16,
}

impl Edge {
    /// Whether a press here grabs it: on it, or one cell beside it.
    pub fn grabs(&self, at: Position) -> bool {
        (self.line.top()..self.line.bottom()).contains(&at.y) && at.x.abs_diff(self.line.x) <= 1
    }

    /// The pane's size, in thousandths of the window, as drawn.
    pub fn size(&self) -> u32 {
        permille(self.width, self.window)
    }

    /// The pane's size with the divider at `at`.
    pub fn size_at(&self, at: Position) -> u32 {
        let (x, now) = (i32::from(at.x), i32::from(self.line.x));
        let width = i32::from(self.width);
        let nth = i32::from(self.nth.max(1));
        let width = match self.pane {
            // The columns grow together: each takes its part of the way.
            PaneId::Tree | PaneId::Section => width + (x - now).div_euclid(nth),
            PaneId::Stash | PaneId::Detail => width - (x - now),
        };
        permille(u16::try_from(width).unwrap_or(0), self.window)
    }
}

/// `cells` in thousandths of the `window`'s width, within [`SIZES`].
fn permille(cells: u16, window: u16) -> u32 {
    let window = u32::from(window.max(1));
    ((u32::from(cells) * 1000 + window / 2) / window).clamp(*SIZES.start(), *SIZES.end())
}

/// A size in thousandths as cells of a `window` this wide.
fn cells(window: u16, permille: u32) -> u16 {
    ((u32::from(window) * permille + 500) / 1000) as u16
}

/// The divider between the left side and the plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Split {
    pub direction: SplitDirection,
    /// Everything the split shares: both sides and the divider.
    pub area: Rect,
    pub divider: Rect,
}

impl Split {
    /// Whether a press here grabs the divider: on it, or one cell beside
    /// it.
    pub fn grabs(&self, at: Position) -> bool {
        let d = self.divider;
        match self.direction {
            SplitDirection::SideBySide => {
                (d.top()..d.bottom()).contains(&at.y) && at.x.abs_diff(d.x) <= 1
            }
            SplitDirection::Stacked => {
                (d.left()..d.right()).contains(&at.x) && at.y.abs_diff(d.y) <= 1
            }
        }
    }

    /// The plan's share, in percent, with the divider at `at`.
    pub fn share_at(&self, at: Position) -> u32 {
        let (plan, total) = match self.direction {
            SplitDirection::SideBySide => (
                self.area.right().saturating_sub(at.x.saturating_add(1)),
                self.area.width,
            ),
            SplitDirection::Stacked => (
                self.area.bottom().saturating_sub(at.y.saturating_add(1)),
                self.area.height,
            ),
        };
        let total = u32::from(total.max(1));
        let share = (u32::from(plan) * 100 + total / 2) / total;
        share.clamp(*SHARES.start(), *SHARES.end())
    }
}

/// The narrowest a plan reads at: one column of days, two, or seven; three
/// of a row of days, which scrolls.
fn plan_min_width(mode: PlanMode, flow: Flow) -> u16 {
    match (mode, flow) {
        (PlanMode::Month, _) => 7 * 8 + 6,
        (PlanMode::Today | PlanMode::Week, Flow::Down) => 26,
        (PlanMode::TwoWeeks, Flow::Down) => 2 * 20 + 1,
        (PlanMode::Today, Flow::Across) => 2 * DAY_COLUMN_MIN + 1,
        (PlanMode::Week | PlanMode::TwoWeeks, Flow::Across) => 3 * DAY_ACROSS_MIN + 2,
    }
}

/// Whether the selected source's lists have a column each: a project's
/// sections, when the lists run across.
pub fn in_columns(vm: &ViewModel) -> bool {
    vm.layout.sources_flow == Flow::Across
        && !vm.sources.lists.is_empty()
        && matches!(vm.sources.selected, Source::Project { .. })
}

/// `share` percent of `total`, rounded.
fn percent(total: u16, share: u32) -> u16 {
    ((u32::from(total) * share + 50) / 100) as u16
}

/// The plan's length out of `total` cells (one is the divider's): its share
/// within both sides' minimums. Without room for both, the plan keeps its
/// own as far as half the space.
fn plan_length(total: u16, share: u32, left_min: u16, plan_min: u16) -> u16 {
    let room = total.saturating_sub(1);
    let most = room
        .saturating_sub(left_min)
        .max(plan_min.min(room / 2 + room % 2));
    percent(total, share).max(plan_min).min(most)
}

/// The panes in `area` for the current view model.
pub fn panes(app: &App, area: Rect) -> Panes {
    let vm = &app.vm;
    let detail = vm.layout.detail_visible && vm.detail.is_some();
    let mut out = Panes::default();
    if super::narrow(app, area.width) {
        narrow_panes(app, area, detail, &mut out);
        return out;
    }
    let window = area.width;
    let mut area = area;
    let plan_min = plan_min_width(vm.plan.mode, vm.layout.plan_flow);
    if detail {
        let plan = plan_min;
        let wants = if vm.layout.sources_visible {
            let stash = vm.sources.stash.as_ref().map_or(0, |_| STASH_MIN + 1);
            plan + 1 + TREE_READS + 1 + LIST_READS + stash
        } else {
            plan
        };
        let configured = match app.pane_size(PaneId::Detail) {
            Some(size) => cells(window, size).max(DETAIL_MIN),
            None => percent(area.width, app.config.layout.detail_width.into()),
        };
        let width = configured
            .min(area.width.saturating_sub(wants + 1))
            .max(DETAIL_MIN.min(configured));
        let (rest, rule, pane) = split_right(area, width);
        out.detail = Some(pane);
        out.edges.push(Edge {
            pane: PaneId::Detail,
            nth: 1,
            line: rule,
            width: pane.width,
            window,
        });
        area = rest;
    }
    if !vm.layout.sources_visible {
        out.plan = Some(area);
        return out;
    }
    let direction = vm.layout.split;
    let share = app.plan_share();
    let (left, divider, plan) = match direction {
        SplitDirection::SideBySide => {
            let stash = vm.sources.stash.as_ref().map_or(0, |_| STASH_MIN + 1);
            let left_min = if detail {
                TREE_READS + 1 + LIST_READS + stash
            } else {
                TREE_MIN + 1 + LIST_MIN + stash
            };
            let width = plan_length(area.width, share, left_min, plan_min);
            split_right(area, width)
        }
        SplitDirection::Stacked => {
            let height = plan_length(area.height, share, LEFT_MIN_HEIGHT, PLAN_MIN_HEIGHT);
            let y = area.bottom() - height;
            (
                Rect::new(
                    area.x,
                    area.y,
                    area.width,
                    area.height.saturating_sub(height + 1),
                ),
                Rect::new(area.x, y.saturating_sub(1), area.width, 1),
                Rect::new(area.x, y, area.width, height),
            )
        }
    };
    out.split = Some(Split {
        direction,
        area,
        divider,
    });
    out.plan = Some(plan);
    left_panes(app, window, left, &mut out);
    out
}

/// One pane at a time: the left side, the plan or the detail, whichever has
/// the focus, with the detail below when it is open and there is room.
fn narrow_panes(app: &App, area: Rect, detail: bool, out: &mut Panes) {
    let pane = match focused_pane(app) {
        Pane::Sources if app.vm.layout.sources_visible => Pane::Sources,
        Pane::Detail if detail => {
            out.detail = Some(area);
            return;
        }
        _ => Pane::Plan,
    };
    let mut main = area;
    if detail && area.height >= DETAIL_BELOW {
        let below = area.height * 2 / 5;
        main.height = area.height - below - 1;
        out.rules
            .push(Rect::new(area.x, main.bottom(), area.width, 1));
        out.detail = Some(Rect::new(area.x, main.bottom() + 1, area.width, below));
    }
    match pane {
        Pane::Sources => left_panes(app, area.width, main, out),
        _ => out.plan = Some(main),
    }
}

/// `area` cut into the rest, a one-cell rule and `width` cells at the right.
fn split_right(area: Rect, width: u16) -> (Rect, Rect, Rect) {
    let width = width.min(area.width.saturating_sub(1));
    let rest = area.width - width - 1;
    (
        Rect::new(area.x, area.y, rest, area.height),
        Rect::new(area.x + rest, area.y, 1, area.height),
        Rect::new(area.x + rest + 1, area.y, width, area.height),
    )
}

/// The left side's columns: the tree (a share of the `window`'s width), the
/// lists, the stash; and the section columns in the lists'.
fn left_panes(app: &App, window: u16, area: Rect, out: &mut Panes) {
    let vm = &app.vm;
    let mut widths = left_widths(
        area.width,
        tree_width(window, app.config.layout.sources_width),
        vm.sources.stash.is_some(),
        focused_left(vm),
    );
    let stored = |pane| app.pane_size(pane).map(|size| cells(window, size));
    resize(&mut widths, stored(PaneId::Tree), stored(PaneId::Stash));
    let edge = |pane, x, width| Edge {
        pane,
        nth: 1,
        line: Rect::new(x, area.y, 1, area.height),
        width,
        window,
    };
    let mut x = area.x;
    let mut before = None;
    for (column, width) in widths {
        if let Some((before, before_width)) = before {
            out.edges.push(match before {
                LeftColumn::Tree => edge(PaneId::Tree, x, before_width),
                _ => edge(PaneId::Stash, x, width),
            });
            x += 1;
        }
        let rect = Some(Rect::new(x, area.y, width, area.height));
        match column {
            LeftColumn::Tree => out.tree = rect,
            LeftColumn::Lists => out.lists = rect,
            LeftColumn::Stash => out.stash = rect,
        }
        x += width;
        before = Some((column, width));
    }
    if let Some(mut lists) = out.lists.filter(|_| in_columns(vm)) {
        if out.tree.is_none() {
            // The project's name, which the tree shows otherwise.
            lists.y += 1;
            lists.height = lists.height.saturating_sub(1);
        }
        let focused = vm.sources.lists.iter().position(super::list_focused);
        let mut scroll = app.scroll.borrow_mut();
        let offset = scroll
            .entry(Slot::Sections(vm.sources.selected.clone()))
            .or_default();
        out.sections = section_columns(
            lists,
            vm.sources.lists.len(),
            stored(PaneId::Section),
            focused,
            offset,
        );
        let whole = out.sections.iter().filter(|c| c.whole());
        for (i, column) in whole.enumerate() {
            if column.area.right() < lists.right() {
                out.edges.push(Edge {
                    pane: PaneId::Section,
                    nth: i as u16 + 1,
                    line: Rect::new(column.area.right(), lists.y, 1, lists.height),
                    width: column.width,
                    window,
                });
            }
        }
    }
}

/// The tree's configured `share` of the window in cells, or the default one's.
fn tree_width(window: u16, share: u16) -> u16 {
    let width = percent(window, share.into());
    if share == iwilldo_config::Layout::default().sources_width {
        width.max(TREE_DEFAULT)
    } else {
        width
    }
}

/// Gives the tree and the stash the widths the user dragged them to, as far
/// as every column keeps its minimum; the lists take the rest.
fn resize(widths: &mut [(LeftColumn, u16)], tree: Option<u16>, stash: Option<u16>) {
    for (column, wanted) in [(LeftColumn::Tree, tree), (LeftColumn::Stash, stash)] {
        let Some(wanted) = wanted else { continue };
        let Some(at) = widths.iter().position(|(c, _)| *c == column) else {
            continue;
        };
        // The room comes from the lists, else from the only other column.
        let Some(other) = widths
            .iter()
            .position(|(c, _)| *c == LeftColumn::Lists)
            .or_else(|| (0..widths.len()).find(|i| *i != at))
        else {
            continue;
        };
        let both = widths[at].1 + widths[other].1;
        let most = both.saturating_sub(left_min(widths[other].0));
        let width = wanted.min(most).max(left_min(column)).min(both);
        widths[at].1 = width;
        widths[other].1 = both - width;
    }
}

fn left_min(column: LeftColumn) -> u16 {
    match column {
        LeftColumn::Tree => TREE_MIN,
        LeftColumn::Lists => LIST_MIN,
        LeftColumn::Stash => STASH_MIN,
    }
}

/// The left columns that fit in `total` cells and their widths, one-cell
/// rules between them. Without room for all, the tree goes first, then the
/// stash, but never the focused one. The tree takes `tree` cells, less
/// while the others want more; the lists and the stash share the rest.
fn left_widths(
    total: u16,
    tree: u16,
    stash: bool,
    focused: Option<LeftColumn>,
) -> Vec<(LeftColumn, u16)> {
    let mut columns = vec![LeftColumn::Tree, LeftColumn::Lists];
    if stash {
        columns.push(LeftColumn::Stash);
    }
    for drop in [LeftColumn::Tree, LeftColumn::Stash, LeftColumn::Lists] {
        let needs = columns.iter().map(|c| left_min(*c) + 1).sum::<u16>() - 1;
        if needs <= total || columns.len() == 1 {
            break;
        }
        if focused != Some(drop) {
            columns.retain(|c| *c != drop);
        }
    }
    let has = |c: LeftColumn| columns.contains(&c);
    let mut room = total.saturating_sub(columns.len() as u16 - 1);
    let mut out = Vec::new();
    if has(LeftColumn::Tree) {
        let others = u16::from(has(LeftColumn::Lists)) * LIST_WANTS
            + u16::from(has(LeftColumn::Stash)) * STASH_WANTS;
        let width = if columns.len() == 1 {
            room
        } else {
            // Titles matter more: the tree leaves the others most of the
            // room, however wide the window.
            let others = others.max(room * 3 / 5);
            let least = if has(LeftColumn::Stash) {
                0
            } else {
                TREE_READS.min(tree).min(room.saturating_sub(LIST_READS))
            };
            tree.min(room.saturating_sub(others))
                .max(least)
                .max(TREE_MIN)
        };
        out.push((LeftColumn::Tree, width));
        room -= width.min(room);
    }
    match (has(LeftColumn::Lists), has(LeftColumn::Stash)) {
        (true, true) => {
            // The lists get four parts to the stash's three.
            let stash = (room * 3 / 7).max(STASH_MIN);
            out.push((LeftColumn::Lists, room.saturating_sub(stash)));
            out.push((LeftColumn::Stash, stash));
        }
        (true, false) => out.push((LeftColumn::Lists, room)),
        (false, true) => out.push((LeftColumn::Stash, room)),
        (false, false) => {}
    }
    out
}

/// `count` columns side by side with one-cell rules between, as many as fit
/// at `min` cells each: the first shown (`offset`, moved so `focused` is
/// shown) and each shown one's x and width.
pub fn columns(
    area: Rect,
    count: usize,
    min: u16,
    focused: Option<usize>,
    offset: &mut usize,
) -> Vec<(usize, Rect)> {
    if count == 0 || area.width == 0 {
        return Vec::new();
    }
    let fit = usize::from(((area.width + 1) / (min + 1)).max(1)).min(count);
    *offset = (*offset).min(count - fit);
    if let Some(f) = focused {
        *offset = (*offset).clamp((f + 1).saturating_sub(fit), f);
    }
    let rules = fit as u16 - 1;
    let usable = area.width.saturating_sub(rules);
    let (each, extra) = (usable / fit as u16, usable % fit as u16);
    let mut x = area.x;
    (0..fit)
        .map(|i| {
            let width = each + u16::from((i as u16) < extra);
            let rect = Rect::new(x, area.y, width, area.height);
            x += width + 1;
            (*offset + i, rect)
        })
        .collect()
}

/// The section columns, scrolled so `focused` is whole. Without a stored
/// `width` they share the room, as many as fit at [`COLUMN_MIN`]. With one,
/// all have it, and the next one shows as much as the room leaves; there is
/// always a divider to take hold of.
fn section_columns(
    area: Rect,
    count: usize,
    width: Option<u16>,
    focused: Option<usize>,
    offset: &mut usize,
) -> Vec<SectionColumn> {
    let whole = |(index, area): (usize, Rect)| SectionColumn {
        index,
        area,
        width: area.width,
    };
    let Some(width) = width else {
        return columns(area, count, COLUMN_MIN, focused, offset)
            .into_iter()
            .map(whole)
            .collect();
    };
    let width = width.max(COLUMN_MIN).min(area.width.saturating_sub(1));
    if width == 0 {
        return Vec::new();
    }
    // Each stands before a divider, the last one too.
    let step = width + 1;
    let fit = usize::from(area.width / step).min(count);
    let room = Rect {
        width: (fit as u16 * step).saturating_sub(1),
        ..area
    };
    let mut out: Vec<SectionColumn> = columns(room, count, width, focused, offset)
        .into_iter()
        .map(whole)
        .collect();
    let next = out.last().map_or(count, |c| c.index + 1);
    let x = room.right() + 1;
    let left = area.right().saturating_sub(x);
    if next < count && left >= PEEK_MIN {
        out.push(SectionColumn {
            index: next,
            area: Rect::new(x, area.y, left.min(width), area.height),
            width,
        });
    }
    out
}

/// Lines a day keeps when the week is out of room: its header and a row.
pub const DAY_MIN: usize = 2;

/// Shares `total` lines between days that want `wants`: everyone gets the
/// same, what a day doesn't need goes to the fuller ones, and what nobody
/// needs evens the days out. Nobody gets less than [`DAY_MIN`], even when
/// that adds up to more than `total` (the caller scrolls).
pub fn share_heights(wants: &[usize], total: usize) -> Vec<usize> {
    let n = wants.len();
    if n == 0 {
        return Vec::new();
    }
    if total <= n * DAY_MIN {
        return vec![DAY_MIN; n];
    }
    let wants: Vec<usize> = wants.iter().map(|w| (*w).max(DAY_MIN)).collect();
    let fits = wants.iter().sum::<usize>() <= total;
    // With room to spare a day gets `level` or what it wants, whichever is
    // more; without, whichever is less.
    let at = |want: usize, level: usize| {
        if fits {
            want.max(level)
        } else {
            want.min(level)
        }
    };
    let mut level = DAY_MIN;
    while wants.iter().map(|w| at(*w, level + 1)).sum::<usize>() <= total {
        level += 1;
    }
    let mut out: Vec<usize> = wants.iter().map(|w| at(*w, level)).collect();
    let mut spare = total - out.iter().sum::<usize>();
    for (height, want) in out.iter_mut().zip(&wants) {
        if spare > 0 && at(*want, level + 1) > *height {
            *height += 1;
            spare -= 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_share_the_height() {
        // Light days: even, the extra lines from the top.
        assert_eq!(
            share_heights(&[2, 3, 2, 2, 2, 2, 2], 37),
            [6, 6, 5, 5, 5, 5, 5]
        );
        // A full day takes what the others have to spare.
        assert_eq!(
            share_heights(&[12, 2, 2, 2, 2, 2, 2], 30),
            [12, 3, 3, 3, 3, 3, 3]
        );
        // Too much for the height: the full ones level out, the rest keep
        // what they need.
        assert_eq!(
            share_heights(&[20, 2, 20, 3, 2, 2, 2], 31),
            [10, 2, 10, 3, 2, 2, 2]
        );
        // Nothing shrinks under a header and a row.
        assert_eq!(share_heights(&[9; 7], 10), [2; 7]);
        assert_eq!(share_heights(&[], 10), Vec::<usize>::new());
        for total in 14..60 {
            for wants in [[2, 9, 4, 2, 30, 1, 7], [2; 7], [40; 7]] {
                let got = share_heights(&wants, total);
                assert_eq!(got.iter().sum::<usize>(), total, "{wants:?} in {total}");
                assert!(got.iter().all(|h| *h >= DAY_MIN));
            }
        }
    }

    #[test]
    fn the_left_side_drops_columns_it_has_no_room_for() {
        use LeftColumn::*;
        // Everything fits: the tree gives way to the lists.
        assert_eq!(left_widths(90, 40, false, None), [(Tree, 36), (Lists, 53)]);
        assert_eq!(left_widths(71, 30, false, None), [(Tree, 28), (Lists, 42)]);
        assert_eq!(left_widths(45, 30, false, None), [(Tree, 16), (Lists, 28)]);
        assert_eq!(
            left_widths(64, 30, true, None),
            [(Tree, 16), (Lists, 26), (Stash, 20)]
        );
        // No room for the tree, unless it has the focus.
        assert_eq!(left_widths(45, 30, true, None), [(Lists, 24), (Stash, 20)]);
        assert_eq!(
            left_widths(45, 30, true, Some(Tree)),
            [(Tree, 16), (Lists, 28)]
        );
        assert_eq!(left_widths(30, 30, true, Some(Stash)), [(Stash, 30)]);
        assert_eq!(left_widths(30, 30, true, Some(Tree)), [(Tree, 30)]);
        assert_eq!(left_widths(30, 30, true, None), [(Lists, 30)]);
    }

    #[test]
    fn columns_scroll_to_the_focus() {
        let area = Rect::new(0, 0, 87, 10);
        let mut offset = 0;
        let shown = |offset: &mut usize, count, focused| -> Vec<(usize, u16, u16)> {
            columns(area, count, 28, focused, offset)
                .into_iter()
                .map(|(i, r)| (i, r.x, r.width))
                .collect()
        };
        assert_eq!(
            shown(&mut offset, 5, None),
            [(0, 0, 29), (1, 30, 28), (2, 59, 28)]
        );
        // Moving right brings the fourth in; moving elsewhere stays put.
        assert_eq!(shown(&mut offset, 5, Some(3))[2].0, 3);
        assert_eq!(offset, 1);
        assert_eq!(shown(&mut offset, 5, None)[0].0, 1);
        assert_eq!(shown(&mut offset, 5, Some(0))[0].0, 0);
        // Fewer than fit share the width.
        offset = 4;
        assert_eq!(shown(&mut offset, 2, None), [(0, 0, 43), (1, 44, 43)]);
        assert!(shown(&mut offset, 0, None).is_empty());
    }

    #[test]
    fn dragged_columns_keep_their_minimums() {
        use LeftColumn::*;
        let sized = |tree, stash| {
            let mut widths = left_widths(100, 30, true, None);
            resize(&mut widths, tree, stash);
            assert_eq!(widths.iter().map(|w| w.1).sum::<u16>(), 98);
            widths
        };
        assert_eq!(
            sized(Some(20), Some(25)),
            [(Tree, 20), (Lists, 53), (Stash, 25)]
        );
        assert_eq!(sized(Some(2), None)[0], (Tree, 16));
        assert_eq!(sized(Some(90), Some(90))[1], (Lists, 22));
        // Alone, a column has everything.
        let mut one = vec![(Lists, 40)];
        resize(&mut one, Some(20), Some(20));
        assert_eq!(one, [(Lists, 40)]);
    }

    #[test]
    fn section_columns_share_one_width() {
        let area = Rect::new(10, 0, 100, 10);
        let shown = |width, count, focused| -> Vec<(usize, u16, u16, u16)> {
            section_columns(area, count, width, focused, &mut 0)
                .into_iter()
                .map(|c| (c.index, c.area.x, c.area.width, c.width))
                .collect()
        };
        // Sharing the room.
        assert_eq!(shown(None, 2, None), [(0, 10, 50, 50), (1, 61, 49, 49)]);
        // Dragged: the third is cut off at the edge.
        assert_eq!(
            shown(Some(40), 3, None),
            [(0, 10, 40, 40), (1, 51, 40, 40), (2, 92, 18, 40)]
        );
        // The focused one is whole.
        assert_eq!(shown(Some(40), 3, Some(2))[1], (2, 51, 40, 40));
        // Room to spare stays empty.
        assert_eq!(shown(Some(30), 2, None).len(), 2);
        // Never the whole pane: its divider stays in reach.
        assert_eq!(shown(Some(300), 3, None), [(0, 10, 99, 99)]);
        assert_eq!(shown(Some(3), 1, None), [(0, 10, 20, 20)]);
    }

    #[test]
    fn a_pane_size_maps_to_its_divider_and_back() {
        for window in [80_u16, 120, 160, 333] {
            for width in (window / 16)..(window / 2) {
                assert_eq!(cells(window, permille(width, window)), width);
            }
        }
        let edge = |pane, nth, width| Edge {
            pane,
            nth,
            line: Rect::new(100, 0, 1, 20),
            width,
            window: 200,
        };
        let at = |x| Position::new(x, 3);
        // To the right: the tree grows, the stash and the detail shrink.
        assert_eq!(edge(PaneId::Tree, 1, 40).size_at(at(110)), 250);
        assert_eq!(edge(PaneId::Stash, 1, 40).size_at(at(110)), 150);
        assert_eq!(edge(PaneId::Detail, 1, 40).size_at(at(90)), 250);
        // Two columns share the way.
        assert_eq!(edge(PaneId::Section, 2, 40).size_at(at(110)), 225);
        assert_eq!(edge(PaneId::Section, 2, 40).size_at(at(100)), 200);
        // The core's limits.
        assert_eq!(edge(PaneId::Tree, 1, 40).size_at(at(0)), 50);
        assert_eq!(edge(PaneId::Detail, 1, 120).size_at(at(0)), 600);
        assert!(edge(PaneId::Tree, 1, 40).grabs(at(101)));
        assert!(!edge(PaneId::Tree, 1, 40).grabs(at(102)));
    }

    #[test]
    fn a_share_maps_to_a_divider_and_back() {
        for (direction, area) in [
            (SplitDirection::SideBySide, Rect::new(0, 0, 160, 40)),
            (SplitDirection::Stacked, Rect::new(3, 2, 80, 100)),
        ] {
            for share in 20..=80 {
                let total = match direction {
                    SplitDirection::SideBySide => area.width,
                    SplitDirection::Stacked => area.height,
                };
                let plan = plan_length(total, share, 10, 10);
                let (x, y) = match direction {
                    SplitDirection::SideBySide => (area.right() - plan - 1, area.y),
                    SplitDirection::Stacked => (area.x, area.bottom() - plan - 1),
                };
                let split = Split {
                    direction,
                    area,
                    divider: Rect::new(x, y, 1, 1),
                };
                assert_eq!(split.share_at(Position::new(x, y)), share, "{direction:?}");
                assert!(split.grabs(Position::new(x, y)));
            }
        }
        // Past either end: the core's limits.
        let split = Split {
            direction: SplitDirection::SideBySide,
            area: Rect::new(0, 0, 100, 20),
            divider: Rect::new(60, 0, 1, 20),
        };
        assert_eq!(split.share_at(Position::new(0, 5)), 85);
        assert_eq!(split.share_at(Position::new(300, 5)), 15);
        assert!(!split.grabs(Position::new(62, 5)));
        assert!(!split.grabs(Position::new(60, 20)));
    }

    #[test]
    fn both_sides_keep_their_minimums() {
        assert_eq!(plan_length(120, 40, 39, 26), 48);
        assert_eq!(plan_length(120, 15, 39, 26), 26);
        assert_eq!(plan_length(120, 85, 39, 26), 80);
        // No room for both: about half each.
        assert_eq!(plan_length(70, 65, 39, 62), 35);
    }
}
