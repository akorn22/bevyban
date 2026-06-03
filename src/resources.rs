use crate::components::GridPos;
use bevy::prelude::{Deref, DerefMut, Entity, Resource};
use std::collections::{HashMap, HashSet};

#[derive(Resource, Default, Debug)]
pub struct StaticLevel {
    pub(crate) walls: HashSet<GridPos>,
    pub(crate) goals: HashSet<GridPos>,
    pub(crate) width: usize,
    pub(crate) height: usize,
}

#[derive(Clone, Debug)]
pub struct MoveState {
    pub(crate) player: GridPos,
    pub(crate) boxes: HashMap<GridPos, Entity>,
}

#[derive(Resource, Default, Debug, Deref, DerefMut)]
pub struct DynamicLevel(Vec<(MoveType, MoveState)>);

#[derive(Debug)]
pub enum MoveType {
    Init,
    Move,
    Push
}
