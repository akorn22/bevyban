use bevyban_core::{Pos, StaticLevel};
use fixedbitset::FixedBitSet;

#[allow(dead_code)]
pub fn format_bitset_map(bitset: &FixedBitSet, map: &StaticLevel) -> String {
    let mut output = String::new();

    for y in 0..map.height {
        for x in 0..map.width {
            let pos = Pos(y * map.width + x);

            let c = if map.walls.contains(pos.0) {
                '#'
            } else if map.goals.contains(pos.0) && bitset.contains(pos.0) {
                '*'
            } else if map.goals.contains(pos.0) {
                '.'
            } else if bitset.contains(pos.0) {
                '·'
            } else {
                'X'
            };

            output.push(c);
        }

        output.push('\n');
    }

    output
}

#[allow(dead_code)]
#[cfg(target_os = "linux")]
pub fn rss_mb() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();

    let kb = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .and_then(|line| line.trim().strip_suffix(" kB"))
        .and_then(|x| x.trim().parse::<usize>().ok())
        .unwrap_or(0);

    kb / 1024
}
