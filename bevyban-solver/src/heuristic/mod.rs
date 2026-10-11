use crate::deadlock::dead_squares::UNREACHABLE;
use crate::level::LevelData;
use crate::state::State;

mod matching;

pub(crate) use matching::MinMatching;

/// Which lower bound A* uses to estimate the pushes left in a state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HeuristicKind {
    /// Sum of each box's push distance to its nearest goal.
    #[default]
    SimpleLowerBound,
    /// Cheapest assignment of boxes to distinct goals.
    MinMatching,
}

impl HeuristicKind {
    /// Every heuristic, e.g. for selection menus.
    pub const ALL: [HeuristicKind; 2] = [Self::SimpleLowerBound, Self::MinMatching];

    /// Short identifier for command line options and logs.
    pub fn id(self) -> &'static str {
        match self {
            Self::SimpleLowerBound => "simple",
            Self::MinMatching => "matching",
        }
    }

    /// Human-readable name.
    pub fn label(self) -> &'static str {
        match self {
            Self::SimpleLowerBound => "simple lower bound",
            Self::MinMatching => "minimum matching",
        }
    }
}

/// Estimates the pushes still needed to solve a state.
///
/// To keep A* push-optimal, an estimate must never exceed the real number of
/// pushes (admissible). If it also drops by at most 1 per push (consistent),
/// A* never has to expand a state twice.
pub(crate) trait Heuristic {
    fn new(data: &LevelData) -> Self;

    /// `None` if the state can't be solved at all.
    fn evaluate(&mut self, state: &State) -> Option<u32>;
}

/// Sums each box's distance to its nearest goal, ignoring the other boxes and
/// that two boxes may pick the same goal.
///
/// Consistent: a push moves one box by one cell, which changes its distance by
/// at most one.
/// see: http://sokobano.de/wiki/index.php?title=Solver#Simple_Lower_Bound
pub(crate) struct SimpleLowerBound {
    goal_distance: Vec<u32>,
}

impl Heuristic for SimpleLowerBound {
    fn new(data: &LevelData) -> Self {
        Self {
            goal_distance: data.goal_distance.clone(),
        }
    }

    #[inline]
    fn evaluate(&mut self, state: &State) -> Option<u32> {
        state.boxes().ones().try_fold(0, |sum, cell| {
            let distance = self.goal_distance[cell];
            (distance != UNREACHABLE).then_some(sum + distance)
        })
    }
}
