//! The colours of the board, its pieces and the marks on it.

use bevy::prelude::Color;

pub const FLOOR_COLOR: Color = Color::srgb_u8(0x3c, 0x3f, 0x46);
pub const WALL_TOP_COLOR: Color = Color::srgb_u8(0x9a, 0xa1, 0xac);
/// The lit upper edge of a wall with no wall above it.
pub const WALL_EDGE_COLOR: Color = Color::srgb_u8(0xc3, 0xc9, 0xd2);
/// The face of a wall toward the bottom of the screen.
pub const WALL_FRONT_COLOR: Color = Color::srgb_u8(0x5d, 0x63, 0x6e);
pub const GOAL_COLOR: Color = Color::srgb_u8(0xf2, 0xc1, 0x4e);
/// The goal's square: the floor tinted with 13% of `GOAL_COLOR`, mixed ahead
/// of time so it looks the same on any background.
pub const GOAL_TINT_COLOR: Color = Color::srgb_u8(0x54, 0x50, 0x47);
/// A goal with a box on it turns green, brackets and tint alike.
pub const FILLED_GOAL_COLOR: Color = Color::srgb_u8(0x57, 0xc7, 0x85);
pub const FILLED_GOAL_TINT_COLOR: Color = Color::srgb_u8(0x40, 0x51, 0x4e);
pub const BOX_COLOR: Color = Color::srgb_u8(0xe0, 0xa0, 0x4a);
pub const BOX_RIM_COLOR: Color = Color::srgb_u8(0x9a, 0x64, 0x20);
pub const BOX_FRONT_COLOR: Color = Color::srgb_u8(0xb8, 0x7a, 0x2c);
pub const PLAYER_TOP_COLOR: Color = Color::srgb_u8(0x7a, 0xa2, 0xff);
pub const PLAYER_SIDE_COLOR: Color = Color::srgb_u8(0x4a, 0x68, 0xc2);
pub const PLAYER_OUTLINE_COLOR: Color = Color::srgb_u8(0x24, 0x38, 0x7a);
pub const PLAYER_EYE_COLOR: Color = Color::srgb_u8(0x15, 0x1a, 0x2e);
pub const SHADOW_COLOR: Color = Color::srgba(0.0, 0.0, 0.0, 0.4);
/// Push distances, small and quiet in the squares' corners.
pub const DISTANCE_COLOR: Color = Color::srgb_u8(0x8d, 0x93, 0xa0);
/// The box-goal matching: its lines, their rings and push counts, and the
/// counts' frame at 55%.
pub const MATCH_COLOR: Color = Color::srgb_u8(0xec, 0xe8, 0xdc);
pub const MATCH_FRAME_COLOR: Color = Color::srgba_u8(0xec, 0xe8, 0xdc, 0x8c);
/// PI-corrals: their outline and box rings, and the area's tint at 16%.
pub const CORRAL_COLOR: Color = Color::srgb_u8(0xb4, 0x8c, 0xff);
pub const CORRAL_TINT_COLOR: Color = Color::srgba_u8(0xb4, 0x8c, 0xff, 0x29);
/// Frozen boxes: their rings, the links between them and their badge.
pub const FREEZE_COLOR: Color = Color::srgb_u8(0xff, 0x5a, 0x5a);
/// Settled boxes, frozen on goals: their rings, and the distances they add.
pub const SETTLED_COLOR: Color = FILLED_GOAL_COLOR;
/// Linear conflicts: the bracket around both boxes and its push count.
pub const CONFLICT_COLOR: Color = Color::srgb_u8(0xf4, 0x72, 0xb6);
/// Dead squares: the colour of their layer, and its hatching at 55%.
pub const DEAD_COLOR: Color = Color::srgb_u8(0xeb, 0x57, 0x57);
pub const DEAD_HATCH_COLOR: Color = Color::srgba_u8(0xeb, 0x57, 0x57, 0x8c);
/// The ring around a picked box and the dots where it can be pushed.
pub const PICK_COLOR: Color = Color::srgb_u8(0x6a, 0xd1, 0xe3);
/// Labels to type, see `labels`: dark letters on a `PICK_COLOR` keycap, so
/// they read as the dots they cover. The typed part is faded.
pub const LABEL_COLOR: Color = Color::srgb_u8(0x15, 0x1a, 0x2e);
pub const LABEL_TYPED_COLOR: Color = Color::srgba_u8(0x15, 0x1a, 0x2e, 0x73);
/// The cell a dragged box would be dropped on: `PICK_COLOR` at 35%.
pub const PICK_TARGET_COLOR: Color = Color::srgba_u8(0x6a, 0xd1, 0xe3, 0x59);
