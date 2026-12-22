//! How the panes share the window (docs/layout.md §The split): the core
//! says what share the plan has, this says how many pixels every pane gets,
//! and stops a share from making a pane too small to use.
//!
//! All of it is logical pixels, computed before painting: how a row or a
//! header is drawn depends on the width it will have.

use iwilldo_core::event::{Flow, PaneId, PlanMode, SplitDirection};

/// The tree is `layout.sources_width` percent of the window, at least this.
const TREE_MIN: f32 = 140.;
/// What a tree nobody sized takes at least and at most: under this the
/// default share cuts project names short, and above it only takes room
/// from task titles.
const TREE_DEFAULT_MIN: f32 = 180.;
const TREE_DEFAULT_MAX: f32 = 300.;
/// The selected source's lists, side by side.
const LISTS_MIN: f32 = 200.;
const STASH_MIN: f32 = 160.;
const STASH_MAX: f32 = 340.;
const PLAN_MIN_WIDTH: f32 = 200.;
const PLAN_MIN_HEIGHT: f32 = 170.;
const LEFT_MIN_HEIGHT: f32 = 120.;
/// A list's column when each has its own: they share the row down to this,
/// then the row scrolls. A column the user sized goes a little further.
const COLUMN_MIN: f32 = 200.;
const COLUMN_SIZED_MIN: f32 = 140.;
const DETAIL_MIN: f32 = 240.;
/// A day's column when a week is a row: they share the row down to this,
/// then the row scrolls.
const DAY_COLUMN_MIN: f32 = 140.;
/// Overdue beside today: its share of the plan, between these.
const OVERDUE_SHARE: f32 = 0.38;
const OVERDUE_MIN: f32 = 180.;
const OVERDUE_MAX: f32 = 460.;

/// What the geometry depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Input {
    /// The window's width and the height between the top bar and the
    /// status bar.
    pub width: f32,
    pub height: f32,
    /// The detail pane's width (as asked for), 0 when it is closed.
    pub detail: f32,
    /// The left side is on screen, and the stash column in it.
    pub left: bool,
    pub stash: bool,
    /// How many lists the selected source has.
    pub lists: usize,
    /// `layout.sources_width`, in percent of the window, and whether that
    /// is the user's number.
    pub tree_percent: f32,
    pub tree_sized: bool,
    /// The width the user gave a list's column and the stash column.
    pub column: Option<f32>,
    pub stash_width: Option<f32>,
    pub split: SplitDirection,
    /// How the days of a week run.
    pub plan_flow: Flow,
    /// The plan's share of the split, 0–1 (a divider being dragged has a
    /// share of its own).
    pub share: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// The split's area: the window without the detail pane.
    pub width: f32,
    pub detail: f32,
    pub height: f32,
    pub tree: f32,
    pub lists: f32,
    /// One list's column when each has its own.
    pub column: f32,
    pub stash: f32,
    pub plan_width: f32,
    pub plan_height: f32,
    plan_flow: Flow,
}

impl Geometry {
    pub fn new(input: &Input) -> Geometry {
        let stacked = input.split == SplitDirection::Stacked;
        let stash_min = if input.stash { STASH_MIN } else { 0. };
        let left_min = TREE_MIN + LISTS_MIN + stash_min;
        let detail = if input.detail > 0. {
            let beside = match (input.left, stacked) {
                (false, _) => PLAN_MIN_WIDTH,
                (true, true) => left_min,
                (true, false) => left_min + PLAN_MIN_WIDTH,
            };
            between(input.detail, DETAIL_MIN, input.width - beside)
        } else {
            0.
        };
        let width = (input.width - detail).max(0.);
        let height = input.height.max(0.);
        if !input.left {
            return Geometry {
                width,
                height,
                detail,
                plan_flow: input.plan_flow,
                plan_width: width,
                plan_height: height,
                tree: 0.,
                lists: 0.,
                column: 0.,
                stash: 0.,
            };
        }
        let (plan_width, plan_height) = if stacked {
            (
                width,
                between(
                    input.share * height,
                    PLAN_MIN_HEIGHT,
                    height - LEFT_MIN_HEIGHT,
                ),
            )
        } else {
            (
                between(input.share * width, PLAN_MIN_WIDTH, width - left_min),
                height,
            )
        };
        let left = if stacked { width } else { width - plan_width };
        let (tree_min, tree_max) = if input.tree_sized {
            (TREE_MIN, f32::INFINITY)
        } else {
            (TREE_DEFAULT_MIN, TREE_DEFAULT_MAX)
        };
        // In a small window the lists' and the stash's minimum comes first.
        let room = (left - LISTS_MIN - stash_min).max(TREE_MIN);
        let tree = between(
            input.width * input.tree_percent / 100.,
            tree_min.min(room),
            tree_max.min(room),
        );
        let rest = (left - tree).max(0.);
        let stash = match (input.stash, input.stash_width) {
            (false, _) => 0.,
            (true, Some(sized)) => between(sized, STASH_MIN, rest - LISTS_MIN),
            (true, None) => {
                let share = if stacked { 0.28 } else { 0.42 };
                between(rest * share, STASH_MIN, STASH_MAX.min(rest - LISTS_MIN))
            }
        };
        let lists = (rest - stash).max(0.);
        let column = match input.column {
            Some(sized) => between(sized, COLUMN_SIZED_MIN, lists),
            None => (lists / input.lists.max(1) as f32)
                .max(COLUMN_MIN)
                .min(lists),
        };
        Geometry {
            width,
            height,
            detail,
            tree,
            lists,
            column,
            stash,
            plan_width,
            plan_height,
            plan_flow: input.plan_flow,
        }
    }

    /// The plan's share as painted, in whole percent (what a released
    /// divider sends).
    pub fn percent(&self, split: SplitDirection) -> u32 {
        let share = match split {
            SplitDirection::SideBySide => self.plan_width / self.width.max(1.),
            SplitDirection::Stacked => self.plan_height / self.height.max(1.),
        };
        (share * 100.).round().clamp(15., 85.) as u32
    }

    /// How wide a pane is painted (what a released edge sends).
    pub fn pane(&self, pane: PaneId) -> f32 {
        match pane {
            PaneId::Tree => self.tree,
            PaneId::Section => self.column,
            PaneId::Stash => self.stash,
            PaneId::Detail => self.detail,
        }
    }

    /// How wide one of the plan's columns is.
    pub fn plan_column(&self, mode: PlanMode) -> f32 {
        match (mode, self.plan_flow) {
            (PlanMode::Month, _) => self.plan_width / 7.,
            (PlanMode::Week | PlanMode::TwoWeeks, Flow::Across) => {
                (self.plan_width / 7.).max(DAY_COLUMN_MIN)
            }
            (PlanMode::TwoWeeks, Flow::Down) => self.plan_width / 2.,
            (PlanMode::Today | PlanMode::Week, _) => self.plan_width,
        }
    }

    /// Overdue's column beside today.
    pub fn overdue_column(&self) -> f32 {
        between(self.plan_width * OVERDUE_SHARE, OVERDUE_MIN, OVERDUE_MAX)
    }
}

/// `value` limited to `min..=max`; the minimum wins when they cross.
fn between(value: f32, min: f32, max: f32) -> f32 {
    value.min(max).max(min).round()
}

/// The heights of a week's days in a column `total` high. `needs` is what
/// each day's rows take, and no day gets less than `min`.
///
/// They start equal. A day that needs more takes it from the days with
/// room to spare; when there isn't enough for everyone, the days that need
/// least keep all they need and the fullest ones share the rest.
pub fn share_heights(total: f32, needs: &[f32], min: f32) -> Vec<f32> {
    let needs: Vec<f32> = needs.iter().map(|n| n.max(min)).collect();
    let sum: f32 = needs.iter().sum();
    let raise = sum <= total;
    // With room to spare the smallest days are raised to a common level,
    // without it the largest are lowered to one. Both are "the level where
    // the sum fits", found between the extremes.
    let at = |level: f32| -> Vec<f32> {
        needs
            .iter()
            .map(|n| if raise { n.max(level) } else { n.min(level) }.max(min))
            .collect()
    };
    let (mut low, mut high) = (min, total.max(min));
    for _ in 0..40 {
        let middle = f32::midpoint(low, high);
        if at(middle).iter().sum::<f32>() > total {
            high = middle;
        } else {
            low = middle;
        }
    }
    at(low)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(width: f32, height: f32, share: f32) -> Input {
        Input {
            width,
            height,
            detail: 0.,
            left: true,
            stash: false,
            lists: 3,
            tree_percent: 25.,
            tree_sized: false,
            column: None,
            stash_width: None,
            split: SplitDirection::SideBySide,
            plan_flow: Flow::Down,
            share,
        }
    }

    #[test]
    fn the_plan_gets_its_share_and_the_left_side_the_rest() {
        let g = Geometry::new(&input(1440., 800., 0.4));
        assert_eq!(g.plan_width, 576.);
        assert_eq!(g.plan_height, 800.);
        assert_eq!(g.tree + g.lists, 1440. - 576.);
        assert_eq!(g.percent(SplitDirection::SideBySide), 40);
        let g = Geometry::new(&Input {
            split: SplitDirection::Stacked,
            ..input(1440., 800., 0.55)
        });
        assert_eq!(g.plan_width, 1440.);
        assert_eq!(g.plan_height, 440.);
        assert_eq!(g.tree + g.lists, 1440.);
        assert_eq!(g.percent(SplitDirection::Stacked), 55);
    }

    #[test]
    fn a_share_never_makes_a_pane_too_small() {
        for stash in [false, true] {
            let small = Input {
                detail: 307.,
                stash,
                ..input(1024., 600., 0.85)
            };
            let g = Geometry::new(&small);
            assert!(g.tree >= TREE_MIN && g.lists >= LISTS_MIN, "{g:?}");
            assert!(!stash || g.stash >= STASH_MIN, "{g:?}");
            assert_eq!(g.tree + g.lists + g.stash + g.plan_width, g.width);
            let g = Geometry::new(&Input {
                share: 0.15,
                ..small
            });
            assert!(g.plan_width >= PLAN_MIN_WIDTH, "{g:?}");
        }
        let g = Geometry::new(&Input {
            split: SplitDirection::Stacked,
            ..input(1024., 600., 0.85)
        });
        assert_eq!(g.height - g.plan_height, LEFT_MIN_HEIGHT);
    }

    #[test]
    fn without_a_left_side_the_plan_has_it_all() {
        let g = Geometry::new(&Input {
            left: false,
            detail: 300.,
            ..input(1000., 700., 0.3)
        });
        assert_eq!((g.plan_width, g.plan_height), (700., 700.));
    }

    #[test]
    fn the_tree_stops_growing_on_a_wide_window() {
        let wide = input(2560., 1300., 0.4);
        assert_eq!(Geometry::new(&wide).tree, TREE_DEFAULT_MAX);
        // Unless the config asks for it.
        let g = Geometry::new(&Input {
            tree_percent: 40.,
            tree_sized: true,
            ..wide
        });
        assert_eq!(g.tree, 1024.);
    }

    #[test]
    fn a_size_the_user_gave_holds_until_a_pane_gets_too_small() {
        let sized = Input {
            stash: true,
            detail: 400.,
            tree_percent: 20.,
            tree_sized: true,
            column: Some(180.),
            stash_width: Some(260.),
            split: SplitDirection::Stacked,
            ..input(1600., 800., 0.5)
        };
        let g = Geometry::new(&sized);
        assert_eq!(
            (g.detail, g.tree, g.column, g.stash),
            (400., 320., 180., 260.)
        );
        // In a small window every pane still has room.
        let g = Geometry::new(&Input {
            width: 900.,
            detail: 500.,
            stash_width: Some(500.),
            ..sized
        });
        assert_eq!(g.detail, 900. - TREE_MIN - LISTS_MIN - STASH_MIN);
        assert!(
            g.tree >= TREE_MIN && g.lists >= LISTS_MIN && g.stash >= STASH_MIN,
            "{g:?}"
        );
        assert_eq!(g.tree + g.lists + g.stash + g.detail, 900.);
    }

    #[test]
    fn list_columns_share_the_room_down_to_a_minimum() {
        let stacked = Input {
            split: SplitDirection::Stacked,
            ..input(1500., 800., 0.5)
        };
        let g = Geometry::new(&stacked);
        assert_eq!((g.lists, g.column), (1200., 400.));
        let g = Geometry::new(&Input {
            lists: 9,
            ..stacked
        });
        assert_eq!(g.column, COLUMN_MIN);
    }

    #[test]
    fn a_weeks_days_side_by_side_stop_shrinking() {
        let across = |width| {
            Geometry::new(&Input {
                split: SplitDirection::Stacked,
                plan_flow: Flow::Across,
                ..input(width, 800., 0.5)
            })
        };
        assert_eq!(across(1400.).plan_column(PlanMode::Week), 200.);
        assert_eq!(across(1400.).plan_column(PlanMode::TwoWeeks), 200.);
        assert_eq!(across(800.).plan_column(PlanMode::Week), DAY_COLUMN_MIN);
        assert_eq!(across(1400.).plan_column(PlanMode::Today), 1400.);
    }

    #[test]
    fn days_share_the_height() {
        // Nothing scheduled: seven equal days.
        let h = share_heights(700., &[50.; 7], 50.);
        assert!(h.iter().all(|h| (h - 100.).abs() < 0.1), "{h:?}");
        // One full day takes from the others, which stay equal.
        let mut needs = [50.; 7];
        needs[2] = 340.;
        let h = share_heights(700., &needs, 50.);
        assert!((h[2] - 340.).abs() < 0.1, "{h:?}");
        assert!((h[0] - 60.).abs() < 0.1, "{h:?}");
        // Too much for everyone: the quiet days keep what they need, the
        // full ones share the rest.
        needs[5] = 500.;
        let h = share_heights(700., &needs, 50.);
        assert!((h[0] - 50.).abs() < 0.1, "{h:?}");
        assert!(
            (h[2] - 225.).abs() < 0.1 && (h[5] - 225.).abs() < 0.1,
            "{h:?}"
        );
        assert!((h.iter().sum::<f32>() - 700.).abs() < 0.5);
        // No room at all: every day keeps its minimum and the column
        // scrolls.
        assert_eq!(share_heights(200., &needs, 50.), vec![50.; 7]);
    }
}
