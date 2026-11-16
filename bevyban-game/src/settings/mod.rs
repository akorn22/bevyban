//! Settings kept between runs, in a RON file in the user's config folder:
//! read at startup, written whenever one of them changes, wherever that
//! happens (a key in the game or, later, the settings page).
//! see: https://github.com/ron-rs/ron

pub mod page;

use crate::keymap::KeySettings;
use crate::replay::{ReplaySpeed, ReplaySteps};
use crate::solving::SolverSettings;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    /// Inserts the settings right away, so every plugin added after this one
    /// can rely on them.
    fn build(&self, app: &mut App) {
        let SettingsFile {
            solver,
            replay_speed,
            replay_steps,
            keys,
        } = path().map(|path| load(&path)).unwrap_or_default();

        app.insert_resource(solver)
            .insert_resource(replay_speed)
            .insert_resource(replay_steps)
            .insert_resource(keys)
            .add_plugins(page::PagePlugin)
            .add_systems(Last, save.run_if(changed));
    }
}

/// The file's contents. Missing fields get their defaults, so a file from an
/// older version still loads.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct SettingsFile {
    solver: SolverSettings,
    replay_speed: ReplaySpeed,
    replay_steps: ReplaySteps,
    keys: KeySettings,
}

/// Where the settings live, e.g. `~/.config/bevyban/settings.ron`, if the
/// system has a config folder.
fn path() -> Option<PathBuf> {
    let dir = dirs::config_dir();
    if dir.is_none() {
        warn!("No config folder, so settings won't be kept");
    }
    Some(dir?.join("bevyban").join("settings.ron"))
}

/// The settings in `path`, or the defaults if there is no file yet. A file
/// that can't be read is renamed out of the way, so the next save doesn't
/// overwrite it.
fn load(path: &Path) -> SettingsFile {
    let Ok(text) = std::fs::read_to_string(path) else {
        return SettingsFile::default();
    };
    match ron::from_str(&text) {
        Ok(settings) => settings,
        Err(error) => {
            let bad = path.with_extension("ron.bad");
            warn!(
                "Can't read {}: {error}; using the defaults and moving it to {}",
                path.display(),
                bad.display()
            );
            if let Err(error) = std::fs::rename(path, &bad) {
                warn!("Can't move {}: {error}", path.display());
            }
            SettingsFile::default()
        }
    }
}

/// Whether a setting changed since the last frame. Not when they were just
/// inserted, which would write the file on every start.
fn changed(
    solver: Res<SolverSettings>,
    replay_speed: Res<ReplaySpeed>,
    replay_steps: Res<ReplaySteps>,
    keys: Res<KeySettings>,
) -> bool {
    let changed = |added: bool, changed: bool| changed && !added;
    changed(solver.is_added(), solver.is_changed())
        || changed(replay_speed.is_added(), replay_speed.is_changed())
        || changed(replay_steps.is_added(), replay_steps.is_changed())
        || changed(keys.is_added(), keys.is_changed())
}

fn save(
    solver: Res<SolverSettings>,
    replay_speed: Res<ReplaySpeed>,
    replay_steps: Res<ReplaySteps>,
    keys: Res<KeySettings>,
) {
    let Some(path) = path() else {
        return;
    };
    let settings = SettingsFile {
        solver: *solver,
        replay_speed: *replay_speed,
        replay_steps: *replay_steps,
        keys: keys.clone(),
    };
    if let Err(error) = write(&path, &settings) {
        warn!("Can't save the settings to {}: {error}", path.display());
    }
}

/// Writes `settings` to `path` through a temporary file, so a crash while
/// writing can't leave half a file behind.
fn write(path: &Path, settings: &SettingsFile) -> std::io::Result<()> {
    let text = ron::ser::to_string_pretty(settings, ron::ser::PrettyConfig::default())
        .map_err(std::io::Error::other)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension("ron.tmp");
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::SettingsFile;
    use crate::keymap::{Column, KeySettings};
    use crate::replay::{ReplaySpeed, ReplaySteps};
    use crate::solving::{SolverKind, SolverSettings};
    use bevyban_solver::solver::HeuristicKind;
    use std::num::NonZeroUsize;

    #[test]
    fn settings_round_trip() {
        let mut settings = SettingsFile {
            solver: SolverSettings {
                solver: SolverKind::Bfs,
                heuristic: HeuristicKind::SimpleLowerBound,
                tunnels: false,
                corrals: true,
                threads: NonZeroUsize::new(3),
                check_moves: false,
            },
            replay_speed: ReplaySpeed::from(50),
            replay_steps: ReplaySteps::PushesOnly,
            keys: KeySettings::default(),
        };
        settings.keys.picked.0[1] = Column::Empty;
        let text = ron::to_string(&settings).unwrap();
        assert_eq!(ron::from_str::<SettingsFile>(&text).unwrap(), settings);
    }

    #[test]
    fn missing_fields_get_defaults() {
        let settings: SettingsFile = ron::from_str("(solver: (solver: Bfs))").unwrap();
        assert_eq!(settings.solver.solver, SolverKind::Bfs);
        assert!(settings.solver.tunnels);
        assert_eq!(settings.replay_speed, ReplaySpeed::default());
    }

    #[test]
    fn heuristics_are_saved_by_id() {
        let text = ron::to_string(&SolverSettings::default()).unwrap();
        let id = HeuristicKind::default().id();
        assert!(text.contains(&format!(r#"heuristic:"{id}""#)), "{text}");
        let unknown = ron::from_str::<SolverSettings>(r#"(heuristic: "none")"#);
        assert!(unknown.is_err());
    }

    #[test]
    fn speeds_round_to_the_nearest_step() {
        assert_eq!(ReplaySpeed::from(9).steps_per_second(), 10);
        assert_eq!(ReplaySpeed::from(1000).steps_per_second(), 200);
        assert_eq!(ReplaySpeed::from(0).steps_per_second(), 1);
    }
}
