//! Helpers shared by the unit tests.

use bevyban_core::{LevelIR, MoveState, StaticLevel, parse_sok};

/// The first level of `xsb`.
pub(crate) fn level(xsb: &str) -> (StaticLevel, MoveState) {
    parse_sok(xsb).unwrap()[0].to_solver_level()
}

/// The levels of `file` in the game's level folder.
pub(crate) fn pack(file: &str) -> Vec<LevelIR> {
    let path = format!("../bevyban-game/assets/levels/{file}");
    parse_sok(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Deterministic pseudo-random numbers, from a 64-bit linear congruential
/// generator with Knuth's MMIX constants.
/// see: https://en.wikipedia.org/wiki/Linear_congruential_generator
pub(crate) struct Lcg(pub(crate) u64);

impl Lcg {
    /// The top 31 bits of the next state, which are the most random ones.
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
}
