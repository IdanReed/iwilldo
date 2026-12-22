//! Where the panes go: the tree, the selected source's lists, the stash
//! column, the divider, the plan and the detail pane, as rectangles
//! (`docs/layout.md`). Drawing and the mouse both ask here, so a drag lands
//! where the divider is drawn. The core decides the split's direction and
//! share; the minimum sizes on top of them are this shell's.

use iwilldo_core::event::{PlanMode, SplitDirection};
use ratatui::layout::{Position, Rect};

use super::{LeftColumn, Pane, focused_left, focused_pane};
use crate::app::App;

/// The left columns' smallest widths; one that doesn't get it is left out.
const TREE_MIN: u16 = 16;
const LIST_MIN: u16 = 22;
const STASH_MIN: u16 = 20;
/// The tree shrinks (to its minimum) until the lists and the stash get
/// these.
const LIST_WANTS: u16 = 40;
const STASH_WANTS: u16 = 30;
/// The detail pane shrinks to this before the split loses room.
const DETAIL_MIN: u16 = 32;
/// The smallest halves of a stacked split.
const LEFT_MIN_HEIGHT: u16 = 6;
const PLAN_MIN_HEIGHT: u16 = 8;
/// A section's column in the stacked split.
const COLUMN_MIN: u16 = 28;
/// A narrow terminal shows the detail under the focused pane from this
/// height.
const DETAIL_BELOW: u16 = 24;

/// The shares the core accepts (`docs/layout.md`, "The split").
pub const SHARES: std::ops::RangeInclusive<u32> = 15..=85;

/// The panes of one frame; `None`: not shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Panes {
    pub tree: Option<Rect>,
    pub lists: Option<Rect>,
    pub stash: Option<Rect>,
    pub plan: Option<Rect>,
    pub detail: Option<Rect>,
    pub split: Option<Split>,
    /// The one-cell lines between the other panes.
    pub rules: Vec<Rect>,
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

/// The narrowest a plan reads at: one column of days, two, or seven.
fn plan_min_width(mode: PlanMode) -> u16 {
    match mode {
        PlanMode::Today | PlanMode::Week => 26,
        PlanMode::TwoWeeks => 2 * 20 + 1,
        PlanMode::Month => 7 * 8 + 6,
    }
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
    if detail {
        let plan = plan_min_width(vm.plan.mode);
        let wants = if vm.layout.sources_visible {
            let stash = vm.sources.stash.as_ref().map_or(0, |_| STASH_MIN + 1);
            plan + 1 + TREE_MIN + 1 + LIST_MIN + stash
        } else {
            plan
        };
        let configured = percent(area.width, app.config.layout.detail_width.into());
        let width = configured
            .min(area.width.saturating_sub(wants + 1))
            .max(DETAIL_MIN.min(configured));
        let (rest, rule, pane) = split_right(area, width);
        out.detail = Some(pane);
        out.rules.push(rule);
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
            let left_min = TREE_MIN + 1 + LIST_MIN + stash;
            let width = plan_length(area.width, share, left_min, plan_min_width(vm.plan.mode));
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
/// lists, the stash.
fn left_panes(app: &App, window: u16, area: Rect, out: &mut Panes) {
    let vm = &app.vm;
    let widths = left_widths(
        area.width,
        percent(window, app.config.layout.sources_width.into()),
        vm.sources.stash.is_some(),
        focused_left(vm),
    );
    let mut x = area.x;
    for (column, width) in widths {
        if x > area.x {
            out.rules.push(Rect::new(x, area.y, 1, area.height));
            x += 1;
        }
        let rect = Some(Rect::new(x, area.y, width, area.height));
        match column {
            LeftColumn::Tree => out.tree = rect,
            LeftColumn::Lists => out.lists = rect,
            LeftColumn::Stash => out.stash = rect,
        }
        x += width;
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
    let min = |c: LeftColumn| match c {
        LeftColumn::Tree => TREE_MIN,
        LeftColumn::Lists => LIST_MIN,
        LeftColumn::Stash => STASH_MIN,
    };
    let mut columns = vec![LeftColumn::Tree, LeftColumn::Lists];
    if stash {
        columns.push(LeftColumn::Stash);
    }
    for drop in [LeftColumn::Tree, LeftColumn::Stash, LeftColumn::Lists] {
        let needs = columns.iter().map(|c| min(*c) + 1).sum::<u16>() - 1;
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
            tree.min(room.saturating_sub(others)).max(TREE_MIN)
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

/// The stacked split's section columns.
pub fn section_columns(
    area: Rect,
    count: usize,
    focused: Option<usize>,
    offset: &mut usize,
) -> Vec<(usize, Rect)> {
    columns(area, count, COLUMN_MIN, focused, offset)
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
