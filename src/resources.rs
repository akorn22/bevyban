use crate::solver::common::SolverResult;
use crate::solver::progress::ProgressReport;
use bevy::math::IVec2;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::{Deref, DerefMut, Entity, Resource};
use bevy::tasks::Task;
use crossbeam::channel::Receiver;

#[derive(Resource, Default, Debug, Clone)]
pub struct StaticLevel {
    pub(crate) walls: HashSet<Pos>,
    pub(crate) goals: HashSet<Pos>,
    pub(crate) width: usize,
    pub(crate) height: usize,
}

#[derive(Clone, Debug)]
pub struct MoveState {
    pub(crate) player: Pos,
    pub(crate) boxes: HashMap<Pos, Entity>,
}

#[derive(Resource, Default, Debug, Deref, DerefMut)]
pub struct DynamicLevel(Vec<(MoveType, MoveState)>);

#[derive(Debug)]
pub enum MoveType {
    Init,
    Move,
    Push,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, Deref, DerefMut)]
pub struct Pos(pub usize);

impl Pos {
    pub fn add_dir(self, dir: IVec2, width: usize, height: usize) -> Option<Pos> {
        let target = self.0 as isize + dir.x as isize + dir.y as isize * width as isize;

        if target < 0 || target >= (width * height) as isize {
            return None;
        }

        Some(Pos(target as usize))
    }
}

#[derive(Resource, Debug)]
pub struct SolutionTask {
    pub task: Task<SolverResult>,
    pub receiver: Receiver<ProgressReport>,
}

#[derive(Resource, Debug)]
pub struct Solution {
    pub s: Vec<IVec2>,
    pub i: usize,
}
