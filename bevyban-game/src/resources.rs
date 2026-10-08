use crate::loader::{LevelPack, LevelPackInfo};
use bevy::asset::Handle;
use bevy::platform::collections::HashMap;
use bevy::prelude::{Deref, DerefMut, Entity, Resource};
use bevy::tasks::Task;
use bevyban_core::Pos;
use bevyban_core::{Direction, MoveType};
use bevyban_solver::common::SolverResult;
use bevyban_solver::progress::ProgressReport;
use crossbeam::channel::Receiver;
use std::collections::VecDeque;
use std::time::Instant;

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

#[derive(Resource, Debug, Deref, DerefMut)]
pub struct StaticLevel(pub bevyban_core::StaticLevel);

impl StaticLevel {
    pub fn new(width: usize, height: usize) -> Self {
        Self(bevyban_core::StaticLevel::new(width, height))
    }
}

#[derive(Debug, Default, Clone)]
pub struct MoveEntityState {
    pub player: Pos,
    pub boxes: HashMap<Pos, Entity>,
}

#[derive(Resource)]
pub struct ProgressStats {
    pub samples: VecDeque<(Instant, usize, usize, usize, usize, usize)>,
}

#[derive(Resource, Debug)]
pub struct LevelPacks {
    pub packs: Vec<LevelPackInfo>,
}

#[derive(Resource)]
pub struct CurrentLevelPack {
    pub index: usize,
    pub handle: Handle<LevelPack>,
}

#[derive(Resource, Debug)]
pub struct TargetLevel {
    pub level: usize,
    pub spawned: bool,
}

#[derive(Resource)]
pub struct TargetLevelPack {
    pub index: usize,
}
