use crate::ProgressStats;
use crate::components::{HudText, LevelInfoText, ProgressText};
use crate::loader::LevelPack;
use crate::resources::{
    CurrentLevelPack, DynamicLevel, LevelPacks, SolutionTask, StaticLevel, TargetLevel,
};
use bevy::asset::Assets;
use bevy::prelude::{If, Query, Res, ResMut, Text, With};
use bevyban_core::MoveType;
use num_format::{Locale, ToFormattedString};
use std::time::{Duration, Instant};

pub fn update_hud(
    static_lvl: If<Res<StaticLevel>>,
    dynamic_lvl: If<Res<DynamicLevel>>,
    mut query: Query<&mut Text, With<HudText>>,
) {
    let mut text = query.single_mut().unwrap();

    let (moves, pushes) = (*dynamic_lvl)
        .iter()
        .fold((0, 0), |(moves, pushes), i| match i.0 {
            MoveType::Init => (moves, pushes),
            MoveType::Move => (moves + 1, pushes),
            MoveType::Push => (moves, pushes + 1),
        });
    let won = dynamic_lvl
        .last()
        .unwrap()
        .1
        .boxes
        .keys()
        .all(|pos| static_lvl.0.goals.contains(pos.0));

    text.0 = if won {
        format!("Victory! Moves: {} | Pushes: {}", moves, pushes)
    } else {
        format!("Moves: {} | Pushes: {}", moves, pushes)
    };
}

pub fn update_solver_progress(
    solution: If<Res<SolutionTask>>,
    mut stats: ResMut<ProgressStats>,
    mut query: Query<&mut Text, With<ProgressText>>,
) {
    let Some(p) = solution.receiver.try_iter().last() else {
        return;
    };

    let now = Instant::now();

    stats.samples.push_back((
        now,
        p.visited,
        p.generated,
        p.expanded,
        p.pruned_dead_square,
        p.frontier,
    ));

    // Keep the last 2 seconds.
    let window = Duration::from_secs(2);

    while stats
        .samples
        .front()
        .is_some_and(|(time, ..)| now.duration_since(*time) > window)
    {
        stats.samples.pop_front();
    }

    let mut text = query.single_mut().unwrap();

    let Some(&(old_time, old_visited, old_generated, old_expanded, old_pruned, old_frontier)) =
        stats.samples.front()
    else {
        return;
    };

    let dt = now.duration_since(old_time).as_secs_f64();

    let rate = |current: usize, old: usize| {
        if dt > 0.0 {
            (current as f64 - old as f64) / dt
        } else {
            0.0
        }
    };

    let visited_rate = rate(p.visited, old_visited);
    let generated_rate = rate(p.generated, old_generated);
    let expanded_rate = rate(p.expanded, old_expanded);
    let pruned_rate = rate(p.pruned_dead_square, old_pruned);
    let frontier_rate = rate(p.frontier, old_frontier);

    text.0 = format!(
        "\
Generated: {} ({:.0}/s)
Visited:   {} ({:.0}/s)
Expanded:  {} ({:.0}/s)
Pruned:    {} ({:.0}/s)
Frontier:  {} ({:.0}/s)",
        p.generated.to_formatted_string(&Locale::de),
        generated_rate,
        p.visited.to_formatted_string(&Locale::de),
        visited_rate,
        p.expanded.to_formatted_string(&Locale::de),
        expanded_rate,
        p.pruned_dead_square.to_formatted_string(&Locale::de),
        pruned_rate,
        p.frontier.to_formatted_string(&Locale::de),
        frontier_rate,
    );
}

pub fn update_level_info(
    packs: Res<LevelPacks>,
    current_pack: If<Res<CurrentLevelPack>>,
    target_level: Res<TargetLevel>,
    level_pack_assets: Res<Assets<LevelPack>>,
    mut text: Query<&mut Text, With<LevelInfoText>>,
) {
    let Ok(mut text) = text.single_mut() else {
        return;
    };

    let Some(pack) = level_pack_assets.get(&current_pack.handle) else {
        return;
    };

    let Some(pack_info) = packs.packs.get(current_pack.index) else {
        return;
    };

    text.0 = format!(
        "{}\nLevel {} / {}",
        pack_info.name,
        target_level.level + 1,
        pack.levels.len(),
    );
}
