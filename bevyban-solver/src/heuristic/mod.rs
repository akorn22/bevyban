use crate::deadlock::dead_squares::UNREACHABLE;
use crate::level::LevelData;
use crate::state::State;
use crate::state::expand::Successor;
use std::sync::Arc;

pub(crate) mod frozen;
pub(crate) mod linear_conflicts;
pub(crate) mod matching;

pub(crate) use linear_conflicts::ConflictMatching;
pub(crate) use matching::MinMatching;

/// Minimum matching with the boxes frozen on goals as walls.
pub(crate) type FrozenMatching = MinMatching<frozen::FrozenGoals>;

/// `FrozenMatching` plus linear conflicts. Admissible, but not consistent.
pub(crate) type FrozenConflictMatching = ConflictMatching<frozen::FrozenGoals>;

/// Which lower bound A* uses to estimate the pushes left in a state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HeuristicKind {
    /// Sum of each box's push distance to its nearest goal.
    SimpleLowerBound,
    /// Cheapest assignment of boxes to distinct goals.
    MinMatching,
    /// Minimum matching, plus 2 for each pair of neighbouring boxes that
    /// block each other's pushes towards the goals.
    MatchingLinearConflicts,
    /// Minimum matching, with boxes that are on goals and can never move
    /// again counted as walls.
    MatchingFrozen,
    /// Both of the above. The estimate can drop by more than one push when a
    /// box freezes, which costs A* some repeated expansions but keeps its
    /// solutions push-optimal.
    #[default]
    MatchingFrozenLinearConflicts,
}

impl HeuristicKind {
    /// Every heuristic, e.g. for selection menus.
    pub const ALL: [HeuristicKind; 5] = [
        Self::SimpleLowerBound,
        Self::MinMatching,
        Self::MatchingLinearConflicts,
        Self::MatchingFrozen,
        Self::MatchingFrozenLinearConflicts,
    ];

    /// Short identifier for command line options and logs.
    pub fn id(self) -> &'static str {
        match self {
            Self::SimpleLowerBound => "simple",
            Self::MinMatching => "matching",
            Self::MatchingLinearConflicts => "matching+lc",
            Self::MatchingFrozen => "matching+frozen",
            Self::MatchingFrozenLinearConflicts => "matching+frozen+lc",
        }
    }

    /// The heuristic with this `id`, if any.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|heuristic| heuristic.id() == id)
    }

    /// Human-readable name, short enough for a status line.
    pub fn label(self) -> &'static str {
        match self {
            Self::SimpleLowerBound => "simple lower bound",
            Self::MinMatching => "minimum matching",
            Self::MatchingLinearConflicts => "matching + conflicts",
            Self::MatchingFrozen => "matching + frozen",
            Self::MatchingFrozenLinearConflicts => "frozen + conflicts",
        }
    }

    /// What the heuristic estimates, in a sentence or two for players.
    pub fn description(self) -> &'static str {
        match self {
            Self::SimpleLowerBound => {
                "Adds up each box's pushes to its nearest goal. Quick, but several boxes may count on the same goal."
            }
            Self::MinMatching => {
                "Gives every box a goal of its own, as cheaply as possible, and adds up the pushes."
            }
            Self::MatchingLinearConflicts => {
                "Minimum matching, plus 2 for two boxes side by side that stand in each other's way to the goals."
            }
            Self::MatchingFrozen => {
                "Minimum matching, with boxes stuck on goals counted as walls the others have to go around."
            }
            Self::MatchingFrozenLinearConflicts => {
                "Minimum matching with stuck boxes as walls, plus 2 for boxes in each other's way. Usually searches the fewest states."
            }
        }
    }
}

/// Estimates the pushes still needed to solve a state.
///
/// To keep A* push-optimal, an estimate must never exceed the real number of
/// pushes (admissible). If it also drops by at most 1 per push (consistent),
/// A* never has to expand a state twice. An estimate that is only admissible
/// still keeps A* push-optimal, at the cost of expanding some states again,
/// see `AStarSolver`.
pub(crate) trait Heuristic {
    /// Estimates the successors of one parent, reusing work done for it.
    type Successors<'a>: SuccessorHeuristic
    where
        Self: 'a;

    fn new(data: &Arc<LevelData>) -> Self;

    /// `None` if the state can't be solved at all.
    fn evaluate(&mut self, state: &State) -> Option<u32>;

    /// Prepares estimating the successors of `parent`, which must have an
    /// estimate. Successors can only be estimated through the returned value.
    fn successors(&mut self, parent: &State) -> Self::Successors<'_>;

    /// What `successors` worked out for a parent, to start a later call from.
    /// A heuristic that keeps nothing between calls uses `()`.
    type Snapshot: Default + Send + Sync;

    /// Saves the work of the last `successors` call into `snapshot`.
    fn save(&self, snapshot: &mut Self::Snapshot);

    /// Starts the next `successors` call from `snapshot` instead of from the
    /// last call, e.g. because `snapshot` belongs to the next parent's own
    /// parent and is thus closer to it.
    fn warm_start(&mut self, snapshot: &Self::Snapshot);
}

/// Estimates the successors of the parent it was created for.
pub(crate) trait SuccessorHeuristic {
    /// Same as [`Heuristic::evaluate`] on the successor's state.
    fn evaluate(&mut self, successor: &Successor) -> Option<u32>;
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
    type Successors<'a> = SimpleSuccessors<'a>;

    fn new(data: &Arc<LevelData>) -> Self {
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

    fn successors(&mut self, parent: &State) -> SimpleSuccessors<'_> {
        let h = self
            .evaluate(parent)
            .expect("expanded states have an estimate");

        SimpleSuccessors {
            goal_distance: &self.goal_distance,
            h,
        }
    }

    type Snapshot = ();

    fn save(&self, _: &mut ()) {}

    fn warm_start(&mut self, _: &()) {}
}

/// A push only changes the moved box's term of the sum.
pub(crate) struct SimpleSuccessors<'a> {
    goal_distance: &'a [u32],
    /// The parent's estimate.
    h: u32,
}

impl SuccessorHeuristic for SimpleSuccessors<'_> {
    #[inline]
    fn evaluate(&mut self, successor: &Successor) -> Option<u32> {
        let to = self.goal_distance[successor.box_to.0];
        (to != UNREACHABLE).then(|| self.h - self.goal_distance[successor.box_from.0] + to)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ConflictMatching, FrozenConflictMatching, FrozenMatching, Heuristic, HeuristicKind,
        MinMatching, SimpleLowerBound, SuccessorHeuristic,
    };
    use crate::level::LevelData;
    use crate::state::expand::Expander;
    use crate::test_helper::pack;
    use bevyban_core::LevelIR;
    use std::collections::{HashSet, VecDeque};
    use std::sync::Arc;

    /// Expands up to `limit` states of every level breadth-first and checks
    /// each successor's estimate against a fresh `evaluate`. Returns how many
    /// successors were deadlocks.
    fn assert_successors_match_fresh<H: Heuristic, const TUNNELS: bool>(
        levels: &[LevelIR],
        limit: usize,
    ) -> usize {
        let mut deadlocks = 0;

        for level in levels {
            let (level, start) = level.to_level();
            let mut expander = Expander::<TUNNELS>::new(Arc::new(LevelData::new(&level)));
            let mut heuristic = H::new(expander.shared_data());
            let mut fresh = H::new(expander.shared_data());

            let init = expander.initial_state(&start);
            if fresh.evaluate(&init).is_none() {
                continue;
            }
            let mut seen = HashSet::from([init.zobrist.0]);
            let mut queue = VecDeque::from([init]);

            for _ in 0..limit {
                let Some(mut parent) = queue.pop_front() else {
                    break;
                };
                let mut successors = Vec::new();
                expander.expand(&mut parent, &mut successors);
                let mut estimates = heuristic.successors(&parent);
                for successor in &successors {
                    let mut child = parent.clone();
                    successor.apply(&mut child, &expander.shared_data().zobrist);
                    let expected = fresh.evaluate(&child);
                    assert_eq!(estimates.evaluate(successor), expected);

                    if expected.is_none() {
                        deadlocks += 1;
                    } else if seen.insert(child.zobrist.0) {
                        queue.push_back(child);
                    }
                }
            }
        }

        deadlocks
    }

    #[test]
    fn heuristics_are_found_by_id() {
        for heuristic in HeuristicKind::ALL {
            assert_eq!(HeuristicKind::from_id(heuristic.id()), Some(heuristic));
        }
        assert_eq!(HeuristicKind::from_id("none"), None);
    }

    #[test]
    fn simple_successors_match_fresh() {
        let microban = pack("Microban_155.xsb");
        assert_successors_match_fresh::<SimpleLowerBound, false>(&microban, 200);
        assert_successors_match_fresh::<SimpleLowerBound, true>(&microban, 200);
    }

    #[test]
    fn matching_successors_match_fresh() {
        let deadlocks = |check: fn(&[LevelIR], usize) -> usize| {
            check(&pack("Microban_155.xsb"), 200) + check(&pack("XSokoban_90.xsb"), 200)
        };
        let without = deadlocks(assert_successors_match_fresh::<MinMatching, false>);
        let with = deadlocks(assert_successors_match_fresh::<MinMatching, true>);
        assert!(
            without > 0 && with > 0,
            "no successor was an unmatchable deadlock"
        );
    }

    #[test]
    fn frozen_successors_match_fresh() {
        for file in ["Microban_155.xsb", "XSokoban_90.xsb"] {
            let levels = pack(file);
            assert_successors_match_fresh::<FrozenMatching, false>(&levels, 500);
            assert_successors_match_fresh::<FrozenMatching, true>(&levels, 500);
        }
    }

    #[test]
    fn frozen_conflict_successors_match_fresh() {
        for file in ["Microban_155.xsb", "XSokoban_90.xsb"] {
            let levels = pack(file);
            assert_successors_match_fresh::<FrozenConflictMatching, false>(&levels, 500);
            assert_successors_match_fresh::<FrozenConflictMatching, true>(&levels, 500);
        }
    }

    #[test]
    fn conflict_successors_match_fresh() {
        for file in ["Microban_155.xsb", "XSokoban_90.xsb"] {
            let levels = pack(file);
            assert_successors_match_fresh::<ConflictMatching, false>(&levels, 200);
            assert_successors_match_fresh::<ConflictMatching, true>(&levels, 200);
        }
    }
}
