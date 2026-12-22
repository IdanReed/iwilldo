//! How the panes share the window (docs/layout.md §The split): the core
//! says what share the plan has, this says how many pixels every pane gets,
//! and stops a share from making a pane too small to use.
//!
//! All of it is logical pixels, computed before painting: how a row or a
//! header is drawn depends on the width it will have.

use iwilldo_core::event::{PlanMode, SplitDirection};

/// The tree is `layout.sources_width` percent of the window, at least this.
const TREE_MIN: f32 = 140.;
/// The most a tree nobody sized takes: the default share is a lot on a wide
/// window, and more than this only takes room from task titles.
const TREE_DEFAULT_MAX: f32 = 300.;
/// The selected source's lists, side by side.
const LISTS_MIN: f32 = 200.;
const STASH_MIN: f32 = 160.;
const STASH_MAX: f32 = 340.;
const PLAN_MIN_WIDTH: f32 = 200.;
const PLAN_MIN_HEIGHT: f32 = 170.;
const LEFT_MIN_HEIGHT: f32 = 120.;
/// A list's column when the split is stacked: they share the row between
/// these, then the row scrolls.
const COLUMN_MIN: f32 = 240.;
const COLUMN_MAX: f32 = 480.;

/// What the geometry depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Input {
    /// The window's width and the height between the top bar and the
    /// status bar.
    pub width: f32,
    pub height: f32,
    /// The detail pane's width, 0 when it is closed.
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
    pub split: SplitDirection,
    /// The plan's share of the split, 0–1 (a divider being dragged has a
    /// share of its own).
    pub share: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Geometry {
    /// The split's area: the window without the detail pane.
    pub width: f32,
    pub height: f32,
    pub tree: f32,
    pub lists: f32,
    /// One list's column when the split is stacked.
    pub column: f32,
    pub stash: f32,
    pub plan_width: f32,
    pub plan_height: f32,
}

impl Geometry {
    pub fn new(input: &Input) -> Geometry {
        let width = (input.width - input.detail).max(0.);
        let height = input.height.max(0.);
        if !input.left {
            return Geometry {
                width,
                height,
                plan_width: width,
                plan_height: height,
                ..Geometry::default()
            };
        }
        let stash_min = if input.stash { STASH_MIN } else { 0. };
        let left_min = TREE_MIN + LISTS_MIN + stash_min;
        let stacked = input.split == SplitDirection::Stacked;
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
        let tree_max = if input.tree_sized {
            f32::INFINITY
        } else {
            TREE_DEFAULT_MAX
        };
        let tree = between(
            input.width * input.tree_percent / 100.,
            TREE_MIN,
            tree_max.min(left - LISTS_MIN - stash_min),
        );
        let rest = (left - tree).max(0.);
        let stash = if input.stash {
            let share = if stacked { 0.28 } else { 0.42 };
            between(rest * share, STASH_MIN, STASH_MAX)
        } else {
            0.
        };
        let lists = (rest - stash).max(0.);
        Geometry {
            width,
            height,
            tree,
            lists,
            column: between(lists / input.lists.max(1) as f32, COLUMN_MIN, COLUMN_MAX),
            stash,
            plan_width,
            plan_height,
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

    /// How wide one of the plan's columns is.
    pub fn plan_column(&self, mode: PlanMode) -> f32 {
        match mode {
            PlanMode::Today | PlanMode::Week => self.plan_width,
            PlanMode::TwoWeeks => self.plan_width / 2.,
            PlanMode::Month => self.plan_width / 7.,
        }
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
            split: SplitDirection::SideBySide,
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
