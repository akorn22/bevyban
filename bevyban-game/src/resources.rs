use bevy::platform::collections::HashMap;
use bevy::prelude::{Deref, DerefMut, Entity, Resource};
use bevy::tasks::Task;
use bevyban_core::Pos;
use bevyban_core::{Direction, MoveType};
use bevyban_solver::common::SolverResult;
use bevyban_solver::progress::ProgressReport;
use crossbeam::channel::Receiver;

#[derive(Resource, Debug)]
pub struct SolutionTask {
    pub task: Task<SolverResult>,
    pub receiver: Receiver<ProgressReport>,
}

#[derive(Resource, Debug)]
pub struct Solution {
    pub s: Vec<Direction>,
    pub i: usize,
}

#[derive(Resource, Deref, DerefMut, Default, Debug)]
pub struct DynamicLevel(pub Vec<(MoveType, MoveEntityState)>);

#[derive(Resource, Debug, Deref, DerefMut, Default)]
pub struct StaticLevel(pub bevyban_core::StaticLevel);

#[derive(Debug, Default, Clone)]
pub struct MoveEntityState {
    pub player: Pos,
    pub boxes: HashMap<Pos, Entity>,
}
