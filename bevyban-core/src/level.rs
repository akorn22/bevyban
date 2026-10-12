use std::borrow::Cow;

#[derive(Clone, Copy, Debug)]
pub enum Tile {
    Wall,
    /// Empty floor the player can never reach, e.g. the padding around a
    /// level. Behaves like a wall but isn't drawn.
    Outside,
    Floor(Occupant),
    Goal(Occupant),
}

#[derive(Clone, Copy, Debug)]
pub enum Occupant {
    None,
    Player,
    Box,
}

#[derive(Debug)]
pub struct LevelIR {
    pub width: usize,
    pub height: usize,
    pub tiles: Vec<Tile>,
    /// From a `Title:` note, or else the title line before the board.
    pub title: Option<String>,
    /// From an `Author:` note.
    pub author: Option<String>,
}

/// A level pack with the notes at the top of its file.
#[derive(Debug)]
pub struct Pack {
    /// From a `Collection:` or `Set:` note.
    pub name: Option<String>,
    /// From an `Author:` note.
    pub author: Option<String>,
    pub levels: Vec<LevelIR>,
}

#[derive(Debug)]
pub enum LevelParseError {
    InvalidPlayerCount(usize),
    BoxGoalMismatch {
        boxes: usize,
        goals: usize,
    },
    /// The player can walk off the edge of the map.
    NotEnclosed,
}

/// The text of a level pack file: UTF-8 if it is valid UTF-8, otherwise
/// Latin-1 (ISO-8859-1), which older packs use and which maps every byte to a
/// character. A leading byte order mark is dropped.
///
/// Using encoding-rs is overkill here as all valid board characters are ASCII,
/// so a wrong codepoint can only garble notes like titles, never a board.
pub fn decode_pack(bytes: &[u8]) -> Cow<'_, str> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => Cow::Borrowed(text),
        Err(_) => Cow::Owned(bytes.iter().map(|&b| char::from(b)).collect()),
    }
}

/// Reads the boards of a level pack, see [`parse_pack`].
pub fn parse_sok(input: &str) -> Result<Vec<LevelIR>, LevelParseError> {
    parse_pack(input).map(|pack| pack.levels)
}

/// Reads a level pack in the SOK format: its boards, and the titles and
/// authors from the surrounding text.
///
/// Boards are told apart from text by their lines: a board is a run of lines
/// made only of board characters, at least 3 x 3, where every row starts with
/// a wall or a box on a goal. Text before the first board describes the pack,
/// text after a board describes that board, except for a title line right
/// before the next board.
/// see: http://sokobano.de/wiki/index.php?title=Sok_format
pub fn parse_pack(input: &str) -> Result<Pack, LevelParseError> {
    let lines: Vec<&str> = input.lines().collect();
    let mut boards = Vec::new();
    // `notes[i]` is the text before board `i`, the last entry the text after
    // the last board.
    let mut notes = Vec::new();

    let (mut next, mut notes_start) = (0, 0);
    while next < lines.len() {
        match board_at(&lines[next..]) {
            Some(rows) => {
                notes.push(&lines[notes_start..next]);
                next += rows.len();
                notes_start = next;
                boards.push(rows);
            }
            None => next += 1,
        }
    }
    notes.push(&lines[notes_start..]);

    // A title line belongs to the board after it, the rest of the text before
    // a board to the board (or pack header) before it.
    let mut title_lines = Vec::with_capacity(boards.len());
    for text in &mut notes[..boards.len()] {
        let (rest, title_line) = split_title_line(text);
        *text = rest;
        title_lines.push(title_line);
    }

    let levels = boards
        .iter()
        .zip(title_lines)
        .zip(&notes[1..])
        .map(|((rows, title_line), notes)| {
            let mut level = finish_level(rows)?;
            level.title = note(notes, "title").or_else(|| title_line.and_then(clean_title));
            level.author = note(notes, "author");
            Ok(level)
        })
        .collect::<Result<_, _>>()?;

    let header = notes[0];
    Ok(Pack {
        name: note(header, "collection").or_else(|| note(header, "set")),
        author: note(header, "author"),
        levels,
    })
}

/// Splits the text before a board into the rest and the board's title line:
/// the last non-blank line, if it is the only one or follows a blank line.
fn split_title_line<'a, 'b>(text: &'b [&'a str]) -> (&'b [&'a str], Option<&'a str>) {
    let text = trim_blank_tail(text);
    match text {
        [rest @ .., title] if rest.last().is_none_or(|line| line.trim().is_empty()) => {
            (trim_blank_tail(rest), Some(title))
        }
        _ => (text, None),
    }
}

fn trim_blank_tail<'a, 'b>(mut text: &'b [&'a str]) -> &'b [&'a str] {
    while let [rest @ .., last] = text
        && last.trim().is_empty()
    {
        text = rest;
    }
    text
}

/// A title line without the `;` that marks comments in older packs, and
/// without quotes around it.
fn clean_title(line: &str) -> Option<String> {
    let title = line.trim().trim_start_matches(';').trim();
    let unquoted = ['"', '\''].iter().find_map(|&quote| {
        title
            .strip_prefix(quote)
            .and_then(|title| title.strip_suffix(quote))
    });
    let title = unquoted.unwrap_or(title).trim();
    (!title.is_empty()).then(|| title.to_owned())
}

/// The value of the first `key: value` line in `text`, ignoring the key's
/// case.
fn note(text: &[&str], key: &str) -> Option<String> {
    let value = text.iter().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim().eq_ignore_ascii_case(key).then_some(value)
    })?;
    // Some packs were joined from files with a byte order mark, which ends up
    // in the text, also as Latin-1 ("ï»¿").
    let value = value
        .replace(['\u{feff}'], "")
        .replace("\u{ef}\u{bb}\u{bf}", "");
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

/// Floor characters besides space. Needed for rows that would otherwise be
/// empty, since an empty line separates boards.
const FLOOR_MARKS: [char; 2] = ['-', '_'];

/// `line` without trailing whitespace, if it can be a board row.
fn board_row(line: &str) -> Option<&str> {
    let row = line.trim_end();
    let is_board_char = |c| matches!(c, '#' | '@' | '+' | '$' | '*' | '.' | ' ' | '-' | '_');
    (!row.is_empty() && row.chars().all(is_board_char)).then_some(row)
}

/// The row with only floor, e.g. an empty row inside a board.
fn is_empty_row(row: &str) -> bool {
    row.chars().all(|c| c == ' ' || FLOOR_MARKS.contains(&c))
}

/// The board whose first row is `lines[0]`, if there is one.
fn board_at<'a>(lines: &[&'a str]) -> Option<Vec<&'a str>> {
    let mut rows: Vec<&str> = lines.iter().map_while(|line| board_row(line)).collect();
    if rows.first().is_none_or(|row| is_empty_row(row)) {
        return None;
    }
    while rows.last().is_some_and(|row| is_empty_row(row)) {
        rows.pop();
    }

    // Keeps short text made of board characters, e.g. a title like "...",
    // from being read as a board.
    let starts_with_wall = |row: &&str| {
        let first = row.trim_start_matches(|c| c == ' ' || FLOOR_MARKS.contains(&c));
        first.is_empty() || first.starts_with(['#', '*'])
    };
    let width = rows
        .iter()
        .map(|row| row.chars().count())
        .max()
        .unwrap_or(0);
    (rows.len() >= 3 && width >= 3 && rows.iter().all(starts_with_wall)).then_some(rows)
}

fn finish_level(rows: &[&str]) -> Result<LevelIR, LevelParseError> {
    let mut level = build_ir(rows);
    validate(&level)?;
    mark_outside(&mut level)?;
    Ok(level)
}

/// Turns empty floor the player can never reach into `Tile::Outside`, and
/// rejects levels whose player area touches the map edge.
///
/// The fill treats boxes as passable since they can be pushed away. Unreached
/// goals and boxes are kept, so sealed decoration (a box on a goal behind
/// walls) survives.
fn mark_outside(level: &mut LevelIR) -> Result<(), LevelParseError> {
    let (width, height) = (level.width, level.height);
    let player = level
        .tiles
        .iter()
        .position(|t| {
            matches!(
                t,
                Tile::Floor(Occupant::Player) | Tile::Goal(Occupant::Player)
            )
        })
        .expect("validate ensures exactly one player");

    let mut reached = vec![false; level.tiles.len()];
    let mut stack = vec![player];
    reached[player] = true;

    while let Some(cell) = stack.pop() {
        let (x, y) = (cell % width, cell / width);
        if x == 0 || y == 0 || x == width - 1 || y == height - 1 {
            return Err(LevelParseError::NotEnclosed);
        }

        for next in [cell - width, cell + 1, cell + width, cell - 1] {
            if !reached[next] && !matches!(level.tiles[next], Tile::Wall) {
                reached[next] = true;
                stack.push(next);
            }
        }
    }

    for (tile, reached) in level.tiles.iter_mut().zip(reached) {
        if !reached && matches!(tile, Tile::Floor(Occupant::None)) {
            *tile = Tile::Outside;
        }
    }

    Ok(())
}

/// Builds the tiles of board rows checked by `board_row`. Short rows are
/// padded with floor.
fn build_ir(rows: &[&str]) -> LevelIR {
    let height = rows.len();
    let width = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0);

    let mut tiles = vec![Tile::Floor(Occupant::None); width * height];

    for (y, row) in rows.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            tiles[y * width + x] = match ch {
                '#' => Tile::Wall,
                '.' => Tile::Goal(Occupant::None),
                '@' => Tile::Floor(Occupant::Player),
                '$' => Tile::Floor(Occupant::Box),
                '*' => Tile::Goal(Occupant::Box),
                '+' => Tile::Goal(Occupant::Player),
                _ => Tile::Floor(Occupant::None),
            }
        }
    }

    LevelIR {
        width,
        height,
        tiles,
        title: None,
        author: None,
    }
}

pub fn validate(ir: &LevelIR) -> Result<(), LevelParseError> {
    let players = ir
        .tiles
        .iter()
        .filter(|e| {
            matches!(
                e,
                Tile::Floor(Occupant::Player) | Tile::Goal(Occupant::Player)
            )
        })
        .count();
    let boxes = ir
        .tiles
        .iter()
        .filter(|e| matches!(e, Tile::Floor(Occupant::Box) | Tile::Goal(Occupant::Box)))
        .count();
    let goals = ir
        .tiles
        .iter()
        .filter(|t| matches!(t, Tile::Goal(_)))
        .count();

    if players != 1 {
        return Err(LevelParseError::InvalidPlayerCount(players));
    }
    if boxes != goals {
        return Err(LevelParseError::BoxGoalMismatch { boxes, goals });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{LevelParseError, Occupant, Tile, decode_pack, parse_pack, parse_sok};

    #[test]
    fn padding_becomes_outside() {
        // Width 6: the two leading spaces of row 0 are padding.
        let level = &parse_sok("  ####\n###@.#\n#  $ #\n######\n").unwrap()[0];
        assert!(matches!(level.tiles[0], Tile::Outside));
        assert!(matches!(level.tiles[1], Tile::Outside));
        // Floor inside the walls (row 2, column 1) stays floor.
        assert!(matches!(level.tiles[13], Tile::Floor(Occupant::None)));
    }

    #[test]
    fn packs_decode_as_utf8_or_latin1() {
        assert_eq!(decode_pack("Fran\u{e7}ois".as_bytes()), "Fran\u{e7}ois");
        assert_eq!(decode_pack(b"Fran\xE7ois"), "Fran\u{e7}ois");
        assert_eq!(decode_pack(b"\xEF\xBB\xBF#####"), "#####");
    }

    #[test]
    fn text_around_boards_is_skipped() {
        let pack = "\
Collection: Test
Copyright (c) someone

1
#####
#@$.#
#####
Title: First
Author: Someone
Comment:
#####
Comment-End:

; Second
 #####
 #@$.#
 #####
";
        let levels = parse_sok(pack).unwrap();
        assert_eq!(levels.len(), 2);
        assert_eq!((levels[0].width, levels[0].height), (5, 3));
        assert_eq!((levels[1].width, levels[1].height), (6, 3));
    }

    #[test]
    fn titles_and_authors_come_from_the_text_around_boards() {
        let pack = "\
Collection: Test pack
Author: Pack Author

;One
#####
#@$.#
#####
Title: First
Author: Someone
Comment:
Not the title of the next board
Comment-End:

;Two
#####
#@$.#
#####

'Three'
#####
#@$.#
#####
Author: Third
Just a note
#####
#@$.#
#####
";
        let pack = parse_pack(pack).unwrap();
        assert_eq!(pack.name.as_deref(), Some("Test pack"));
        assert_eq!(pack.author.as_deref(), Some("Pack Author"));

        let titles: Vec<_> = pack.levels.iter().map(|l| l.title.as_deref()).collect();
        // A `Title:` note wins over the title line, and a line right after
        // other text isn't a title line but a note of the board above.
        assert_eq!(titles, [Some("First"), Some("Two"), Some("Three"), None]);
        let authors: Vec<_> = pack.levels.iter().map(|l| l.author.as_deref()).collect();
        assert_eq!(authors, [Some("Someone"), None, Some("Third"), None]);
    }

    /// Spot checks on packs of the collection, skipped if they're missing.
    #[test]
    fn titles_and_authors_of_real_packs() {
        let read = |file: &str| {
            let path = format!("../bevyban-game/assets/levels/{file}");
            let bytes = std::fs::read(path).ok()?;
            Some(parse_pack(&decode_pack(&bytes)).unwrap())
        };

        if let Some(pack) = read("Sven_1623.xsb") {
            assert_eq!(pack.name.as_deref(), Some("Sven Egevad"));
            assert_eq!(pack.levels[0].title.as_deref(), Some("SE 1"));
            // Level 500's author line ends in a stray byte order mark.
            assert!(
                pack.levels
                    .iter()
                    .all(|l| l.author.as_deref() == Some("Sven Egevad"))
            );
        }
        if let Some(pack) = read("GrigrSpecial_40.xsb") {
            let level = &pack.levels[1];
            assert_eq!(level.title.as_deref(), Some("Jump in Depth"));
            assert_eq!(
                level.author.as_deref(),
                Some("David Holland and GRIGoRusha")
            );
        }
        if let Some(pack) = read("Aymeric_Du_Peloux_282.xsb") {
            // Latin-1.
            assert!(
                pack.levels
                    .iter()
                    .any(|l| l.title.as_deref() == Some("Bonza\u{ef}"))
            );
        }
        if let Some(pack) = read("SokEvo_107.xsb") {
            assert_eq!(pack.author.as_deref(), Some("Lee J Haywood"));
            assert_eq!(pack.levels[0].title.as_deref(), Some("Claire"));
        }
    }

    #[test]
    fn dashes_mark_empty_rows_inside_a_board() {
        // A decorative wall above the board, separated by an empty row.
        let pack = " #\n-\n#####\n#@$.#\n#####\n";
        let levels = parse_sok(pack).unwrap();
        assert_eq!(levels.len(), 1);
        assert_eq!(levels[0].height, 5);
        assert!(matches!(levels[0].tiles[5], Tile::Outside));
    }

    #[test]
    fn rows_may_start_with_a_box_on_a_goal() {
        // A decorative box on a goal outside the walls.
        let levels = parse_sok(" #####\n*#@$.#\n #####\n").unwrap();
        assert_eq!(levels.len(), 1);
    }

    #[test]
    fn board_characters_alone_dont_make_a_board() {
        // Too small, or rows that don't start with a wall.
        assert!(parse_sok("...\n").unwrap().is_empty());
        assert!(parse_sok("###\n###\n").unwrap().is_empty());
        assert!(parse_sok("$$$\n$.$\n$$$\n").unwrap().is_empty());
    }

    /// Every pack in the game's level folder has as many boards as its file
    /// name says, e.g. `Microban_155.xsb`.
    #[test]
    fn packs_have_the_level_count_in_their_name() {
        let Ok(dir) = std::fs::read_dir("../bevyban-game/assets/levels") else {
            return;
        };
        for entry in dir {
            let path = entry.unwrap().path();
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let Some(Ok(expected)) = name.rsplit_once('_').map(|(_, n)| n.parse::<usize>()) else {
                continue;
            };

            let bytes = std::fs::read(&path).unwrap();
            let levels =
                parse_sok(&decode_pack(&bytes)).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert_eq!(levels.len(), expected, "{name}");
        }
    }

    #[test]
    fn open_level_is_rejected() {
        let result = parse_sok("#####\n#@$. \n#####\n");
        assert!(matches!(result, Err(LevelParseError::NotEnclosed)));
    }
}
